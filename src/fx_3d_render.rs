//! GPU side of the 3D fx, drawn into the fx extra window through
//! sabitori's `render_extra_scene` hook. Independent scenes share one
//! render pass and one camera:
//!
//! - [`MaterialScene`]: a seimei renderer (icosphere mesh + lights)
//!   plus a murakumo `MaterialPass` for the shaped objects
//! - [`LightScene`]: fireworks, lightning, explosions and flames
//!   (`hanabi.rs`, `thunder.rs`, `explosion.rs`, `blaze.rs`),
//!   accumulated as unclamped light in murakumo's `GlowPass` and
//!   developed onto the overlay
//! - [`BubbleScene`]: murakumo's `SoapPass` for the soap bubbles
//!   (`bubble.rs`)
//! - [`LiquidScene`]: murakumo's `LiquidPass` for the splashes
//!   (`splash.rs`) and, in its thick shading, blood (`blood.rs`)
//! - [`TornadoScene`]: murakumo's `TwisterPass` for the tornadoes
//!   (`tornado.rs`)
//! - [`VaporScene`]: murakumo's `VaporPass` for smoke and clouds
//!   (`vapor.rs`)
//!
//! Each is built lazily on the first frame that needs it, so a 2D-only
//! setup never touches the GPU here and a fireworks-only setup never
//! compiles the 27-material uber shader.

use std::sync::Arc;

use murakumo::{
    Blast, BlastPass, BoltPass, BoltSegment, Drop, EmberPass, Emitter, Flame, FlamePass, GlowPass, LiquidPass, Ripple, SoapBubble,
    SoapPass, TwisterPass, Vapor, VaporPass,
};

use crate::fx_3d::{Fx3DState, WORLD_PX_PER_UNIT};
use crate::math::ToWorld;
use crate::shape::Shape;
use crate::tornado::Storm;

/// Vertical field of view. Must be perspective — the materials compute
/// `view_dir` per fragment and an orthographic camera breaks the
/// ray-marcher (every fragment but the centre misses the sphere).
const FOV_Y: f32 = std::f32::consts::FRAC_PI_3;
/// Smallest drawn radius, so the scale envelope never collapses to 0.
const MIN_RADIUS: f32 = 0.05;
/// `InstanceData.material.y` — the shaders' roughness slot.
const INSTANCE_ROUGHNESS: f32 = 0.4;
/// `InstanceData.material.w` < -0.5 tells the murakumo shaders to skip
/// fog and read `material.x` as a per-instance clock (the burst's age)
/// instead of global time, so every burst animates from phase 0.
const INSTANCE_MODE_PER_BURST_TIME: f32 = -1.0;

/// 球のマテリアルが下のデスクトップを隠す量。 小さいと Bubble や Glass が白い
/// ウィンドウの上で見えなくなる。 球どうしは火花ほど重ならないので上限まで使う。
const MATERIAL_COVERAGE: f32 = 1.0;
/// 光のにじみの強さ (設定の Glow が 1 の時) と、 現像の明るさ。
const BLOOM: f32 = 0.17;
const EXPOSURE: f32 = 1.0;

/// What `setup_extra_scene` hands us, kept until the renderer is needed.
pub struct GpuHandles {
    pub device: Arc<wgpu::Device>,
    pub queue: Arc<wgpu::Queue>,
    pub format: wgpu::TextureFormat,
    pub width: u32,
    pub height: u32,
}

impl GpuHandles {
    pub fn from_ctx(ctx: &sabitori::GpuContext) -> Self {
        Self {
            device: ctx.device.clone(),
            queue: ctx.queue.clone(),
            format: ctx.surface_format,
            width: ctx.surface_width,
            height: ctx.surface_height,
        }
    }
}

/// 3D を描く extra window 1 枚ぶんの GPU 状態。 fx 全画面とプレビューの
/// 2 枚が同じ手順 (setup で handle を覚える → 初めて描く時に作る → resize に
/// 追従) を踏むので、 ここにまとめる。
#[derive(Default)]
pub struct SceneSlot {
    gpu: Option<GpuHandles>,
    /// 球のマテリアル。 初めて球を描く時に作る。
    materials: Option<MaterialScene>,
    /// 花火・稲妻・爆発・炎。 初めて出す時に作る。
    lights: Option<LightScene>,
    /// シャボン玉。 初めて出す時に作る。
    bubbles: Option<BubbleScene>,
    /// 水しぶき。 初めて出す時に作る。
    water: Option<LiquidScene>,
    /// 血しぶき。 初めて出す時に作る。
    blood: Option<LiquidScene>,
    /// 竜巻。 初めて出す時に作る。
    tornadoes: Option<TornadoScene>,
    /// 煙と雲。 初めて出す時に作る。
    vapors: Option<VaporScene>,
}

impl SceneSlot {
    /// window が (作り直しを含めて) できた時。 前の window の GPU 資源は
    /// 別 surface 向けなので捨てる。
    pub fn setup(&mut self, ctx: &sabitori::GpuContext) {
        *self = Self { gpu: Some(GpuHandles::from_ctx(ctx)), ..Self::default() };
    }

    pub fn resize(&mut self, ctx: &sabitori::GpuContext) {
        self.gpu = Some(GpuHandles::from_ctx(ctx));
        if let Some(m) = self.materials.as_mut() {
            m.renderer.resize(ctx.surface_width, ctx.surface_height);
        }
    }

    pub fn render(&mut self, ctx: &mut sabitori::SceneRenderContext, state: &Fx3DState) {
        if !state.shines() && let Some(l) = self.lights.as_mut() {
            l.glow.release();
            l.blasts.release();
            l.flames = None;
        }
        if state.bubbles.is_empty() && let Some(b) = self.bubbles.as_mut() {
            b.soap.release();
        }
        if state.splashes.is_empty() && let Some(w) = self.water.as_mut() {
            w.liquid.release();
        }
        if state.tornadoes.is_empty() && let Some(t) = self.tornadoes.as_mut() {
            t.twisters.release();
        }
        if state.vapors.is_empty() && let Some(v) = self.vapors.as_mut() {
            v.pass.release();
        }
        if state.bloods.is_empty() && let Some(b) = self.blood.as_mut() {
            b.liquid.release();
        }
        if state.is_empty() {
            return;
        }
        let view = View::new(ctx);
        if !state.bursts.is_empty() && self.materials.is_none() {
            self.materials = self.gpu.as_ref().and_then(MaterialScene::new);
        }
        let (device, queue) = (ctx.device, ctx.queue);
        // 光は別の面に貯めておき、 最後に重ねる。
        let lights = state.shines().then(|| {
            let l = self
                .lights
                .get_or_insert_with(|| LightScene::new(device, ctx.surface_format, ctx.depth_format));
            l.gather(ctx, &view, state);
            &*l
        });
        // シャボン玉も、 玉どうしを別の面で重ねてから乗せる。
        let bubbles = (!state.bubbles.is_empty()).then(|| {
            let b = self
                .bubbles
                .get_or_insert_with(|| BubbleScene::new(device, ctx.surface_format, ctx.depth_format));
            b.gather(ctx, &view, state);
            &*b
        });
        let water = (!state.splashes.is_empty()).then(|| {
            let w = self.water.get_or_insert_with(|| LiquidScene::new(LiquidPass::new(device, ctx.surface_format, Some(ctx.depth_format))));
            w.gather(ctx, &view, |to, drops, ripples| state.splashes.collect(to, drops, ripples));
            &*w
        });
        let blood = (!state.bloods.is_empty()).then(|| {
            let b = self.blood.get_or_insert_with(|| LiquidScene::new(LiquidPass::thick(device, ctx.surface_format, Some(ctx.depth_format))));
            b.gather(ctx, &view, |to, drops, _| state.bloods.collect(to, drops));
            &*b
        });
        let vapors = (!state.vapors.is_empty()).then(|| {
            let v = self.vapors.get_or_insert_with(|| VaporScene::new(device, ctx.surface_format, ctx.depth_format));
            v.gather(ctx, &view, state);
            &*v
        });
        let tornadoes = (!state.tornadoes.is_empty()).then(|| {
            let t = self.tornadoes.get_or_insert_with(|| TornadoScene::new(device, ctx.surface_format, ctx.depth_format));
            t.gather(ctx, &view, state);
            &*t
        });
        let mut pass = ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("hanabifx-3d"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: ctx.surface_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    // Transparent so the desktop shows through the overlay.
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: ctx.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        if let Some(m) = self.materials.as_mut().filter(|_| !state.bursts.is_empty()) {
            m.render(device, queue, &mut pass, &view, state);
        }
        if let Some(t) = tornadoes {
            t.twisters.composite(&mut pass);
        }
        if let Some(v) = vapors {
            v.pass.composite(&mut pass);
        }
        if let Some(b) = bubbles {
            b.soap.composite(&mut pass);
        }
        for w in [blood, water].into_iter().flatten() {
            w.liquid.composite(&mut pass);
        }
        if let Some(l) = lights {
            l.glow.composite(queue, &mut pass);
        }
    }

    /// window を閉じた時。 GPU 資源を手放す。
    pub fn release(&mut self) {
        *self = Self::default();
    }
}

/// 1 フレームぶんのカメラと、 論理 px → world の換算。
struct View {
    logical: (f32, f32),
    view: glam::Mat4,
    proj: glam::Mat4,
    eye: glam::Vec3,
}

impl View {
    /// ctx is in physical px; bursts were recorded in logical px.
    fn new(ctx: &sabitori::SceneRenderContext) -> Self {
        let logical = (ctx.width as f32 / ctx.scale_factor, ctx.height as f32 / ctx.scale_factor);
        let (view, proj, eye) = camera(logical.0, logical.1);
        Self { logical, view, proj, eye }
    }

    fn view_proj(&self) -> glam::Mat4 {
        self.proj * self.view
    }

    /// murakumo の描画パスに渡す (view_proj、 射影行列の `[1][1]`)。
    fn projection(&self) -> ([[f32; 4]; 4], f32) {
        (self.view_proj().to_cols_array_2d(), self.proj.y_axis.y)
    }

    /// 論理 px (左上原点、 y 下向き、 z は手前が正) からの換算。
    fn to_world(&self) -> ToWorld {
        ToWorld { center: (self.logical.0 / 2.0, self.logical.1 / 2.0), per_px: 1.0 / WORLD_PX_PER_UNIT }
    }
}

/// 光を貯めて現像する物 (花火・稲妻・爆発・炎) 一式。
struct LightScene {
    blasts: BlastPass,
    /// 炎が出ている間だけ持つ。
    flames: Option<FlamePass>,
    bolts: BoltPass,
    embers: EmberPass,
    glow: GlowPass,
    // 毎フレーム詰め直す列 (確保し直さないよう使い回す)。
    blast_list: Vec<Blast>,
    flame_list: Vec<Flame>,
    bolt_list: Vec<BoltSegment>,
    emitters: Vec<Emitter>,
}

impl LightScene {
    fn new(device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Self {
        let mut glow = GlowPass::new(device, color, Some(depth));
        glow.set_exposure(EXPOSURE);
        Self {
            blasts: BlastPass::new(device),
            flames: None,
            bolts: BoltPass::new(device),
            embers: EmberPass::new(device),
            glow,
            blast_list: Vec::new(),
            flame_list: Vec::new(),
            bolt_list: Vec::new(),
            emitters: Vec::new(),
        }
    }

    /// 光を貯めて、 にじませる所まで。 画面には [`GlowPass::composite`] が重ねる。
    fn gather(&mut self, ctx: &mut sabitori::SceneRenderContext, view: &View, state: &Fx3DState) {
        if let Some(look) = state.look() {
            self.glow.set_bloom(BLOOM * look.glow);
            self.glow.set_whiten(look.white);
        }
        self.blast_list.clear();
        self.flame_list.clear();
        self.bolt_list.clear();
        self.emitters.clear();
        let to = view.to_world();
        state.hanabi.collect(&to, &mut self.emitters);
        state.thunder.collect(&to, &mut self.bolt_list, &mut self.emitters);
        state.explosions.collect(&to, &mut self.blast_list, &mut self.emitters);
        state.blazes.collect(&to, &mut self.flame_list, &mut self.emitters);

        let (device, queue, size) = (ctx.device, ctx.queue, (ctx.width, ctx.height));
        let (view_proj, scale_y) = view.projection();
        self.blasts.update_camera(queue, view_proj, scale_y, size);
        self.bolts.update_camera(queue, view_proj, scale_y, size);
        self.embers.update_camera(queue, view_proj, scale_y, size);
        let smoky = !state.explosions.is_empty();
        if smoky {
            self.blasts.draw(device, queue, ctx.encoder, size, &self.blast_list);
        } else {
            self.blasts.release();
        }
        if state.blazes.is_empty() {
            self.flames = None;
        } else {
            let flames = self.flames.get_or_insert_with(|| FlamePass::new(device));
            flames.update_camera(queue, view_proj, scale_y, size);
            flames.draw(device, queue, ctx.encoder, size, &self.flame_list);
        }
        // 下を隠す煙が先、 足し算の火の粉が最後。
        let mut pass = self.glow.begin(device, ctx.encoder, size);
        if smoky {
            self.blasts.composite(&mut pass);
        }
        if let Some(flames) = &self.flames {
            flames.composite(&mut pass);
        }
        self.bolts.render(device, queue, &mut pass, &self.bolt_list);
        self.embers.render(device, queue, &mut pass, &self.emitters);
        drop(pass);
        self.glow.blur(ctx.encoder);
    }
}

/// 水しぶきか血しぶき一式。
struct LiquidScene {
    liquid: LiquidPass,
    // 毎フレーム詰め直す列 (確保し直さないよう使い回す)。
    drops: Vec<Drop>,
    ripples: Vec<Ripple>,
}

impl LiquidScene {
    fn new(liquid: LiquidPass) -> Self {
        Self { liquid, drops: Vec::new(), ripples: Vec::new() }
    }

    fn gather(
        &mut self,
        ctx: &mut sabitori::SceneRenderContext,
        view: &View,
        collect: impl FnOnce(&ToWorld, &mut Vec<Drop>, &mut Vec<Ripple>),
    ) {
        self.drops.clear();
        self.ripples.clear();
        collect(&view.to_world(), &mut self.drops, &mut self.ripples);
        let size = (ctx.width, ctx.height);
        let (view_proj, scale_y) = view.projection();
        self.liquid.update_camera(ctx.queue, view_proj, scale_y, size);
        self.liquid.draw(ctx.device, ctx.queue, ctx.encoder, size, &self.drops, &self.ripples);
    }
}

/// 煙と雲一式。
struct VaporScene {
    pass: VaporPass,
    /// 毎フレーム詰め直す (確保し直さないよう使い回す)。
    list: Vec<Vapor>,
}

impl VaporScene {
    fn new(device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Self {
        Self { pass: VaporPass::new(device, color, Some(depth)), list: Vec::new() }
    }

    fn gather(&mut self, ctx: &mut sabitori::SceneRenderContext, view: &View, state: &Fx3DState) {
        self.list.clear();
        state.vapors.collect(&view.to_world(), &mut self.list);
        let size = (ctx.width, ctx.height);
        let (view_proj, scale_y) = view.projection();
        self.pass.update_camera(ctx.queue, view_proj, scale_y, size);
        self.pass.draw(ctx.device, ctx.queue, ctx.encoder, size, &self.list);
    }
}

/// 竜巻一式。
struct TornadoScene {
    twisters: TwisterPass,
    /// 毎フレーム詰め直す (確保し直さないよう使い回す)。
    storm: Storm,
}

impl TornadoScene {
    fn new(device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Self {
        Self { twisters: TwisterPass::new(device, color, Some(depth)), storm: Storm::default() }
    }

    fn gather(&mut self, ctx: &mut sabitori::SceneRenderContext, view: &View, state: &Fx3DState) {
        self.storm.clear();
        state.tornadoes.collect(&view.to_world(), &mut self.storm);
        let size = (ctx.width, ctx.height);
        let (view_proj, scale_y) = view.projection();
        self.twisters.update_camera(ctx.queue, view_proj, scale_y, size);
        let Storm { twisters, behind, front } = &self.storm;
        self.twisters.draw(ctx.device, ctx.queue, ctx.encoder, size, twisters, behind, front);
    }
}

/// シャボン玉一式。
struct BubbleScene {
    soap: SoapPass,
    /// 毎フレーム詰め直す列 (確保し直さないよう使い回す)。
    list: Vec<SoapBubble>,
}

impl BubbleScene {
    fn new(device: &wgpu::Device, color: wgpu::TextureFormat, depth: wgpu::TextureFormat) -> Self {
        Self { soap: SoapPass::new(device, color, Some(depth)), list: Vec::new() }
    }

    fn gather(&mut self, ctx: &mut sabitori::SceneRenderContext, view: &View, state: &Fx3DState) {
        self.list.clear();
        state.bubbles.collect(&view.to_world(), &mut self.list);
        let (eye, proj) = (view.view.to_cols_array_2d(), view.proj.to_cols_array_2d());
        self.soap.draw(ctx.device, ctx.queue, ctx.encoder, eye, proj, (ctx.width, ctx.height), &self.list);
    }
}

/// 球のマテリアル一式。
struct MaterialScene {
    renderer: seimei::Renderer,
    mat_pass: murakumo::MaterialPass,
    started_at: std::time::Instant,
}

impl MaterialScene {
    fn new(gpu: &GpuHandles) -> Option<Self> {
        let mut renderer = match seimei::Renderer::new(
            gpu.device.clone(),
            gpu.queue.clone(),
            gpu.format,
            gpu.width,
            gpu.height,
        ) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[hanabifx] 3D renderer init failed: {e}");
                return None;
            }
        };
        // fx is decorative: lowest preset, no post effects.
        let _ = renderer.set_quality(seimei::QualitySettings {
            preset: Some(seimei::QualityPreset::Low),
            msaa: seimei::MsaaSamples::Off,
            shadow: seimei::ShadowQuality::Off,
            normal_mapping: false,
            emissive: true,
            ibl: false,
            skybox: false,
            ssao: false,
            bloom: false,
            ssr: false,
            dof: false,
            edge_bevel: false,
        });
        for shape in Shape::all() {
            renderer.add_mesh(&shape.key(), &shape.mesh(), None);
        }
        let mut mat_pass = murakumo::MaterialPass::new(&renderer);
        mat_pass.set_coverage(MATERIAL_COVERAGE);
        mat_pass.update_lights(&gpu.queue, &seimei::LightUniform::default_lighting());
        Some(Self { renderer, mat_pass, started_at: std::time::Instant::now() })
    }

    fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pass: &mut wgpu::RenderPass<'_>,
        view: &View,
        state: &Fx3DState,
    ) {
        let cam_uniform = seimei::CameraUniform {
            view_proj: view.view_proj().to_cols_array_2d(),
            view: view.view.to_cols_array_2d(),
            position: [view.eye.x, view.eye.y, view.eye.z, 1.0],
            clip_min: [0.0; 4],
            clip_max: [0.0; 4],
            // seimei 0.3 appended fog / fx / skin / resolution slots that
            // the murakumo WGSL never reads; zero is "off" for all of them.
            ..bytemuck::Zeroable::zeroed()
        };
        self.mat_pass.update_camera(queue, &cam_uniform, self.started_at.elapsed().as_secs_f32());

        self.mat_pass.upload_params(queue);

        let to_world = view.to_world();
        let draws: Vec<murakumo::MaterialDraw> = state
            .bursts
            .iter()
            .filter(|b| b.age >= 0.0)
            .filter_map(|b| {
                let mesh = self.renderer.get_mesh(&b.shape.key())?;
                let world = glam::Vec3::from(to_world.zoomed(b.zoom).point([b.pos.0, b.pos.1, b.z * WORLD_PX_PER_UNIT]));
                // Spinning about a random axis is what sells "3D ball,
                // not a sticker" as the procedural pattern sweeps across.
                let rot = b.rest * glam::Quat::from_axis_angle(glam::Vec3::from(b.rot_axis), b.angle());
                let radius = (b.radius * b.scale_curve() * b.zoom.size).max(MIN_RADIUS);
                let model = glam::Mat4::from_scale_rotation_translation(glam::Vec3::splat(radius), rot, world);
                let alpha = (b.alpha() * b.opacity).clamp(0.0, 1.0);
                Some(murakumo::MaterialDraw {
                    material_index: b.material_index,
                    mesh,
                    instance: seimei::InstanceData {
                        model: model.to_cols_array_2d(),
                        color: [b.color.r, b.color.g, b.color.b, alpha],
                        material: [b.age, INSTANCE_ROUGHNESS, b.material_index as f32, INSTANCE_MODE_PER_BURST_TIME],
                        // murakumo dispatches on material_index and never
                        // reads this; STANDARD is the inert value.
                        model_id: seimei::MODEL_STANDARD,
                    },
                    layer: murakumo::LayerInstance::none(),
                    params: b.params_now(),
                    seed: 0.0,
                })
            })
            .collect();

        self.mat_pass.render(device, queue, pass, &draws);
    }
}

/// Perspective camera placed so the z=0 plane spans exactly the screen
/// at `WORLD_PX_PER_UNIT`. Returns `(view, proj, eye)`.
fn camera(logical_w: f32, logical_h: f32) -> (glam::Mat4, glam::Mat4, glam::Vec3) {
    let world_h = logical_h / WORLD_PX_PER_UNIT;
    let dist = world_h / (2.0 * (FOV_Y / 2.0).tan());
    let eye = glam::vec3(0.0, 0.0, dist);
    let proj = glam::Mat4::perspective_rh(FOV_Y, logical_w / logical_h, 0.1, 1000.0);
    let view = glam::Mat4::look_at_rh(eye, glam::Vec3::ZERO, glam::Vec3::Y);
    (view, proj, eye)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FxParams, FxRenderMode};
    use crate::material::FxMaterial;

    const W: u32 = 640;
    const H: u32 = 400;
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
    const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

    /// 本番と同じ `SceneSlot::render` を画面外のテクスチャに通す。
    struct Offscreen {
        gpu: sabitori::GpuContext,
        slot: SceneSlot,
    }

    impl Offscreen {
        fn new() -> Option<Self> {
            Self::sized((W, H), 1)
        }

        /// 論理 `(w, h)` を `scale` 倍の画素で描く (2 = Retina)。 幅は 64 の倍数
        /// (読み戻しの 1 行を 256 バイト境界に揃えるため)。
        fn sized((w, h): (u32, u32), scale: u32) -> Option<Self> {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let options = wgpu::RequestAdapterOptions::default();
            let Ok(adapter) = pollster::block_on(instance.request_adapter(&options)) else {
                eprintln!("GPU アダプタが無いのでスキップ");
                return None;
            };
            let (device, queue) = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
            let gpu = sabitori::GpuContext {
                device: Arc::new(device),
                queue: Arc::new(queue),
                surface_format: FORMAT,
                depth_format: DEPTH,
                surface_width: w * scale,
                surface_height: h * scale,
                scale_factor: scale as f32,
            };
            let mut slot = SceneSlot::default();
            slot.setup(&gpu);
            Some(Self { gpu, slot })
        }

        /// 描いて画素ごとの BGRA を返す。
        fn draw(&mut self, state: &Fx3DState) -> Vec<[u8; 4]> {
            self.draw_bytes(state).chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()
        }

        fn draw_bytes(&mut self, state: &Fx3DState) -> Vec<u8> {
            let (width, height) = (self.gpu.surface_width, self.gpu.surface_height);
            let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
            let texture = |format, usage| {
                self.gpu.device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
            };
            let color = texture(FORMAT, wgpu::TextureUsages::COPY_SRC);
            let depth = texture(DEPTH, wgpu::TextureUsages::empty());
            let row = width * 4;
            let readback = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: (row * height) as u64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            let mut ctx = sabitori::SceneRenderContext {
                device: &self.gpu.device,
                queue: &self.gpu.queue,
                encoder: &mut encoder,
                surface_view: &color.create_view(&Default::default()),
                depth_view: &depth.create_view(&Default::default()),
                surface_format: FORMAT,
                depth_format: DEPTH,
                width,
                height,
                scale_factor: self.gpu.scale_factor,
            };
            self.slot.render(&mut ctx, state);
            encoder.copy_texture_to_buffer(
                color.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None },
                },
                size,
            );
            self.gpu.queue.submit([encoder.finish()]);
            readback.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
            self.gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
            readback.slice(..).get_mapped_range().expect("mapped").to_vec()
        }
    }

    fn params(material: FxMaterial) -> FxParams {
        let mut p = FxParams {
            render_mode: FxRenderMode::Effects3D,
            material,
            ..Default::default()
        };
        material.apply_motion(&mut p);
        p
    }

    /// 光っている画素の重心と数。
    fn lit(img: &[[u8; 4]]) -> ((f32, f32), usize) {
        let (mut x, mut y, mut n) = (0.0, 0.0, 0);
        for (i, p) in img.iter().enumerate() {
            if p[..3].iter().any(|&c| c > 40) {
                x += (i as u32 % W) as f32;
                y += (i as u32 / W) as f32;
                n += 1;
            }
        }
        ((x / n.max(1) as f32, y / n.max(1) as f32), n)
    }

    #[test]
    fn 花火は頂点を中心に開いて_最後は何も残らない() {
        let Some(mut off) = Offscreen::new() else { return };
        let mut state = Fx3DState::default();
        state.burst(320.0, 380.0, &params(FxMaterial::Hanabi));
        state.tick(0.2);
        let (_, rocket) = lit(&off.draw(&state));
        assert!(rocket > 0, "打ち上げの玉が見える");
        for _ in 0..30 {
            state.tick(1.0 / 60.0);
        }
        let ((x, y), bloom) = lit(&off.draw(&state));
        assert!(bloom > rocket * 20, "開くと広がる {rocket} → {bloom}");
        assert!((x - 320.0).abs() < 20.0 && (y - 170.0).abs() < 40.0, "中心 ({x}, {y})");
        assert!(off.slot.materials.is_none(), "花火だけなら球のシェーダは作らない");
        for _ in 0..300 {
            state.tick(1.0 / 60.0);
        }
        assert!(state.is_empty());
    }

    #[test]
    fn 花火の設定で白飛びとにじみが変わる() {
        let Some(mut off) = Offscreen::new() else { return };
        // 毎回同じ花火を、 開いて間もない一番明るい所で撮る。
        let mut shot = |white_3d, glow_3d| {
            let mut state = Fx3DState::default();
            state.burst(320.0, 100.0, &FxParams { white_3d, glow_3d, ..params(FxMaterial::Hanabi) });
            for _ in 0..12 {
                state.tick(1.0 / 60.0);
            }
            off.draw(&state)
        };
        let blown = |img: &[[u8; 4]]| img.iter().filter(|p| p[..3].iter().all(|&c| c > 215)).count();
        let (colored, photo) = (blown(&shot(0.0, 1.0)), blown(&shot(1.0, 1.0)));
        assert!(photo > 50 && colored * 3 < photo, "白く飛んだ画素 White 0: {colored} / 1: {photo}");
        let covered = |img: &[[u8; 4]]| img.iter().filter(|p| p[3] > 8).count();
        let (sharp, soft) = (covered(&shot(1.0, 0.0)), covered(&shot(1.0, 2.0)));
        assert!(soft > sharp * 3 / 2, "光る範囲 Glow 0: {sharp} / 2: {soft}");
    }

    /// `material` を出して少し進めた絵の、 描けている画素の数。
    fn drawn(off: &mut Offscreen, p: &FxParams) -> usize {
        let mut state = Fx3DState::default();
        state.burst(320.0, 260.0, p);
        for _ in 0..9 {
            state.tick(1.0 / 60.0);
        }
        off.draw(&state).iter().filter(|p| p.iter().any(|c| *c > 8)).count()
    }

    #[test]
    fn 大きさはどの見た目にも効く() {
        let Some(mut off) = Offscreen::new() else { return };
        for m in FxMaterial::all() {
            let mut area = |size_3d| drawn(&mut off, &FxParams { size_3d, ..params(m) }) as f32;
            let (small, normal) = (area(0.5), area(1.0));
            // 稲妻は小さくしても空から来るので、 面積の差は小さい。
            assert!(small > 0.0 && normal > small * 1.2, "{}: {small} → {normal}", m.label());
        }
    }

    #[test]
    fn 爆発の周りは光らない() {
        let Some(mut off) = Offscreen::new() else { return };
        let mut area = |m, glow_3d| drawn(&mut off, &FxParams { glow_3d, ..params(m) });
        assert_eq!(area(FxMaterial::Boom, 3.0), area(FxMaterial::Boom, 0.0), "Glow を上げても広がらない");
        assert!(area(FxMaterial::Spark, 3.0) > area(FxMaterial::Spark, 0.0) * 5 / 4, "稲妻はにじむ");
    }

    #[test]
    fn 球と花火が同じ画面に描ける() {
        let Some(mut off) = Offscreen::new() else { return };
        let mut state = Fx3DState::default();
        // 左に球、 右の上端近くで花火 (その場で開く)。
        state.burst(100.0, 200.0, &params(FxMaterial::from_slug("glass").expect("glass")));
        state.burst(500.0, 100.0, &params(FxMaterial::Hanabi));
        for _ in 0..12 {
            state.tick(1.0 / 60.0);
        }
        let img = off.draw(&state);
        let half = |left: bool| {
            let side = img.iter().enumerate().filter(|(i, _)| ((*i as u32 % W) < W / 2) == left);
            side.filter(|(_, p)| p[..3].iter().any(|&c| c > 20)).count()
        };
        assert!(half(true) > 100 && half(false) > 100, "左 {} 右 {}", half(true), half(false));
    }

    #[test]
    fn 同じマテリアルでも一個ごとに色相を変えられる() {
        let Some(mut off) = Offscreen::new() else { return };
        let mut state = Fx3DState::default();
        // 左は赤、 右は青の立方体。 後から上げた方の色に揃ってしまわないこと。
        let cube = FxMaterial::from_slug("hologram").expect("hologram");
        for (x, hue) in [(160.0, 0.0), (480.0, 0.66)] {
            state.burst(x, 250.0, &FxParams { hue_3d: hue, palette: crate::config::FxPalette::Mono, ..params(cube) });
        }
        for _ in 0..12 {
            state.tick(1.0 / 60.0);
        }
        let img = off.draw(&state);
        // BGRA の (赤, 青) の合計。
        let sum = |left: bool| {
            let side = img.iter().enumerate().filter(|(i, _)| ((*i as u32 % W) < W / 2) == left);
            side.fold((0u64, 0u64), |(r, b), (_, p)| (r + p[2] as u64, b + p[0] as u64))
        };
        let (left, right) = (sum(true), sum(false));
        assert!(left.0 > left.1 * 2, "左は赤 (赤, 青) = {left:?}");
        assert!(right.1 > right.0 * 2, "右は青 (赤, 青) = {right:?}");
    }

    #[test]
    fn 白い画面の上でも_bubble_が白く飛ばない() {
        let Some(mut off) = Offscreen::new() else { return };
        let mut state = Fx3DState::default();
        state.burst(320.0, 260.0, &params(FxMaterial::BUBBLE));
        for _ in 0..12 {
            state.tick(1.0 / 60.0);
        }
        // 明るい下地に premultiplied のまま重ね、 3 色とも振り切れた画素を数える。
        const PAPER: u32 = 238;
        let (mut drawn, mut blown) = (0, 0);
        for [b, g, r, a] in off.draw(&state) {
            if a == 0 && b.max(g).max(r) == 0 {
                continue;
            }
            drawn += 1;
            let over = |c: u8| c as u32 + PAPER * (255 - a as u32) / 255;
            blown += [b, g, r].into_iter().all(|c| over(c) >= 255) as u32;
        }
        assert!(drawn > 500, "描けている画素 {drawn}");
        assert!(blown * 50 < drawn, "白く飛んだ画素 {blown} / {drawn}");
    }

    /// 目で見るための書き出し先。 `name_幅x高さ_fフレーム.bgra` で置く。
    fn shoot(off: &mut Offscreen, state: &mut Fx3DState, name: &str, frames: &[u32]) {
        let dir = std::env::var("HANABIFX_SNAPSHOT_DIR").expect("HANABIFX_SNAPSHOT_DIR");
        let (w, h) = (off.gpu.surface_width, off.gpu.surface_height);
        for frame in 1..=frames.iter().copied().max().unwrap_or(0) {
            state.tick(1.0 / 60.0);
            if frames.contains(&frame) {
                std::fs::write(format!("{dir}/{name}_{w}x{h}_f{frame:03}.bgra"), off.draw_bytes(state)).expect("write");
            }
        }
        state.clear();
    }

    /// `HANABIFX_SNAPSHOT_DIR=<dir> cargo test -- --ignored 見た目を書き出す`
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn マテリアルの見た目を書き出す() {
        let mut off = Offscreen::new().expect("gpu");
        let mut state = Fx3DState::default();
        for m in FxMaterial::all().filter(|m| *m != FxMaterial::Hanabi) {
            state.burst(320.0, 260.0, &params(m));
            shoot(&mut off, &mut state, &m.slug(), &[12]);
        }
    }

    /// クリックで出した時と同じ、 実際の画面に近い大きさで。
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn シャボン玉の見た目を書き出す() {
        let mut off = Offscreen::sized((1280, 800), 2).expect("gpu");
        let mut state = Fx3DState::default();
        state.burst(640.0, 500.0, &FxParams { count: 12, spread: 360.0, ..params(FxMaterial::BUBBLE) });
        shoot(&mut off, &mut state, "bubble", &[6, 14, 30, 60, 84, 96, 108, 120]);
    }

    /// 出てすぐ・途中・終わり近くの 3 枚ずつ。
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn 形のある物の見た目を書き出す() {
        let mut off = Offscreen::sized((640, 400), 2).expect("gpu");
        let mut state = Fx3DState::default();
        for m in FxMaterial::all().filter(|m| *m != FxMaterial::Hanabi) {
            let frames = [6, 18, 48];
            state.burst(320.0, 250.0, &params(m));
            shoot(&mut off, &mut state, &m.slug(), &frames);
        }
    }

    /// クリックで出した時と同じ形で。
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn 専用の描き方をする物の見た目を書き出す() {
        let mut off = Offscreen::sized((1280, 800), 2).expect("gpu");
        let mut state = Fx3DState::default();
        for (material, frames) in [
            (FxMaterial::LIGHTNING, [2, 4, 8, 12, 16, 22, 28, 36]),
            (FxMaterial::Spark, [2, 5, 9, 14, 20, 28, 36, 45]),
            (FxMaterial::Boom, [2, 5, 9, 15, 24, 38, 56, 76]),
            (FxMaterial::WATER, [3, 8, 14, 22, 32, 42, 54, 70]),
            (FxMaterial::TORNADO, [4, 12, 24, 48, 80, 110, 130, 150]),
            (FxMaterial::FIRE, [3, 8, 16, 28, 40, 54, 66, 78]),
            (FxMaterial::AURA, [3, 8, 16, 30, 50, 66, 80, 94]),
            (FxMaterial::SMOKE, [6, 18, 36, 56, 76, 96, 116, 134]),
            (FxMaterial::CLOUD, [3, 8, 16, 40, 80, 110, 136, 156]),
            (FxMaterial::BLOOD, [1, 3, 6, 12, 30, 55, 80, 98]),
        ] {
            state.burst(640.0, 560.0, &FxParams { count: 12, spread: 360.0, ..params(material) });
            shoot(&mut off, &mut state, &material.slug(), &frames);
        }
    }

    /// Size を変えた時の見え方。 代表だけ。
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn 大きさ違いの見た目を書き出す() {
        let mut off = Offscreen::sized((1280, 800), 1).expect("gpu");
        let mut state = Fx3DState::default();
        for (material, frame) in [
            (FxMaterial::Hanabi, 60),
            (FxMaterial::Boom, 15),
            (FxMaterial::Spark, 12),
            (FxMaterial::WATER, 22),
            (FxMaterial::BUBBLE, 45),
            (FxMaterial::FIRE, 18),
            (FxMaterial::from_slug("crystal").unwrap(), 24),
        ] {
            for size_3d in [0.5, 1.0, 2.0] {
                state.burst(640.0, 560.0, &FxParams { count: 12, spread: 360.0, size_3d, ..params(material) });
                shoot(&mut off, &mut state, &format!("size-{}-{size_3d:.1}", material.slug()), &[frame]);
            }
        }
    }

    /// 花火は遠近と細かい粒が見え方を左右するので、 実際の画面に近い大きさで描く。
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn 花火の見た目を書き出す() {
        let mut off = Offscreen::sized((1280, 800), 2).expect("gpu");
        let mut state = Fx3DState::default();
        // 1 発ごとに種類が変わるので 4 発。
        for shell in 0..4 {
            state.burst(640.0, 600.0, &params(FxMaterial::Hanabi));
            shoot(&mut off, &mut state, &format!("hanabi{shell}"), &[24, 37, 48, 66, 96, 130]);
        }
    }

    /// 色の付く花火 (菊と牡丹) だけを、 いろいろな配色で。
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn 花火の色違いを書き出す() {
        let mut off = Offscreen::sized((1280, 800), 2).expect("gpu");
        let mut state = Fx3DState::default();
        for shell in 0..16 {
            state.burst(640.0, 600.0, &params(FxMaterial::Hanabi));
            // 4 種類が順に回るうちの前半 2 つ。
            if shell % 4 < 2 {
                shoot(&mut off, &mut state, &format!("color{shell:02}"), &[46, 62, 84, 100]);
            }
            state.clear();
        }
    }

    /// White の値ごとに、 同じ 4 種類の花火を並べて見比べる。
    #[test]
    #[ignore = "見た目の確認用 (画像を書き出すだけ)"]
    fn 花火の白さ違いの見た目を書き出す() {
        let mut off = Offscreen::sized((1280, 800), 2).expect("gpu");
        for white in [0.0, FxParams::default().white_3d, 1.0] {
            let mut state = Fx3DState::default();
            for shell in 0..4 {
                state.burst(640.0, 600.0, &FxParams { white_3d: white, ..params(FxMaterial::Hanabi) });
                shoot(&mut off, &mut state, &format!("white{:02.0}_{shell}", white * 10.0), &[40, 54]);
            }
        }
    }

    #[test]
    fn 画面の四隅が_z0_平面の端に写る() {
        // burst の画面座標 → world 変換と camera が噛み合っていること。
        let (w, h) = (1920.0, 1080.0);
        let (view, proj, _) = camera(w, h);
        let vp = proj * view;
        let corner = glam::vec3((w / 2.0) / WORLD_PX_PER_UNIT, (h / 2.0) / WORLD_PX_PER_UNIT, 0.0);
        let ndc = vp.project_point3(corner);
        assert!((ndc.x - 1.0).abs() < 1e-3, "x={}", ndc.x);
        assert!((ndc.y - 1.0).abs() < 1e-3, "y={}", ndc.y);
    }
}
