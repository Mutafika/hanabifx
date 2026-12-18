//! GPU side of the 3D fx: a seimei renderer (icosphere mesh + camera +
//! lights) plus a murakumo `MaterialPass`, drawn into the fx extra
//! window through sabitori's `render_extra_scene` hook.
//!
//! Built lazily — the first frame that actually has a 3D burst — so a
//! 2D-only setup never allocates the renderer or compiles the 27
//! material pipelines.

use std::sync::Arc;

use crate::config::{Config, FxRenderMode};
use crate::fx_3d::{Fx3DState, HUE_PARAM_INDEX};

/// Screen scale of the 3D scene: one world unit = this many logical px
/// on the z=0 plane. The murakumo shaders ray-march a unit sphere, so a
/// ~30 px sphere keeps their detail readable.
const WORLD_PX_PER_UNIT: f32 = 30.0;
/// Vertical field of view. Must be perspective — the materials compute
/// `view_dir` per fragment and an orthographic camera breaks the
/// ray-marcher (every fragment but the centre misses the sphere).
const FOV_Y: f32 = std::f32::consts::FRAC_PI_3;
/// Icosphere subdivision. 2 = 320 tris: smooth at ~30 px, cheap enough
/// to draw dozens of copies.
const SPHERE_SUBDIVISIONS: u32 = 2;
/// Mesh key inside the seimei renderer.
const SPHERE_MESH: &str = "burst_sphere";
/// Smallest drawn radius, so the scale envelope never collapses to 0.
const MIN_RADIUS: f32 = 0.05;
/// `InstanceData.material.y` — the shaders' roughness slot.
const INSTANCE_ROUGHNESS: f32 = 0.4;
/// `InstanceData.material.w` < -0.5 tells the murakumo shaders to skip
/// fog and read `material.x` as a per-instance clock (the burst's age)
/// instead of global time, so every burst animates from phase 0.
const INSTANCE_MODE_PER_BURST_TIME: f32 = -1.0;

/// Explosion (18) tuning for the composite Boom. Param slots:
/// 0 = Force, 1 = Heat, 2 = Speed, 3 = Smoke.
const BOOM_MATERIAL: usize = 18;
const BOOM_PARAMS: [(usize, f32); 4] = [
    (0, 2.5), // Force: fill the unit sphere
    (1, 3.0), // Heat max: white-yellow core
    (2, 2.5), // Speed: alive without overshooting the 0.3 s life
    (3, 0.0), // Smoke off: no grey fade-out
];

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
/// 2 枚が同じ手順 (setup で handle を覚える → 初めて描く時に renderer を
/// 作る → resize に追従) を踏むので、 ここにまとめる。
#[derive(Default)]
pub struct SceneSlot {
    gpu: Option<GpuHandles>,
    /// 最初に 3D burst を描く時に初めて作る (2D だけなら一生 None)。
    renderer: Option<Fx3dRenderer>,
}

impl SceneSlot {
    /// window が (作り直しを含めて) できた時。 前の window の renderer は
    /// 別 surface 向けなので捨てる。
    pub fn setup(&mut self, ctx: &sabitori::GpuContext) {
        *self = Self { gpu: Some(GpuHandles::from_ctx(ctx)), renderer: None };
    }

    pub fn resize(&mut self, ctx: &sabitori::GpuContext) {
        self.gpu = Some(GpuHandles::from_ctx(ctx));
        if let Some(r) = self.renderer.as_mut() {
            r.resize(ctx.surface_width, ctx.surface_height);
        }
    }

    pub fn render(&mut self, ctx: &mut sabitori::SceneRenderContext, state: &Fx3DState, cfg: &Config) {
        if state.bursts.is_empty() {
            return;
        }
        if self.renderer.is_none() {
            let Some(gpu) = self.gpu.as_ref() else { return };
            self.renderer = Fx3dRenderer::new(gpu);
        }
        if let Some(r) = self.renderer.as_mut() {
            r.render(ctx, state, cfg);
        }
    }

    /// window を閉じた時。 GPU 資源を手放す。
    pub fn release(&mut self) {
        *self = Self::default();
    }
}

pub struct Fx3dRenderer {
    renderer: seimei::Renderer,
    mat_pass: murakumo::MaterialPass,
    started_at: std::time::Instant,
}

impl Fx3dRenderer {
    pub fn new(gpu: &GpuHandles) -> Option<Self> {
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
        renderer.add_mesh(
            SPHERE_MESH,
            &seimei::procedural::icosphere(1.0, SPHERE_SUBDIVISIONS),
            None,
        );
        let mut mat_pass = murakumo::MaterialPass::new(&renderer);
        mat_pass.update_lights(&gpu.queue, &seimei::LightUniform::default_lighting());
        for (slot, v) in BOOM_PARAMS {
            mat_pass.set_param(BOOM_MATERIAL, slot, v);
        }
        Some(Self { renderer, mat_pass, started_at: std::time::Instant::now() })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    pub fn render(&mut self, ctx: &mut sabitori::SceneRenderContext, state: &Fx3DState, cfg: &Config) {
        if state.bursts.is_empty() {
            return;
        }
        let Some(mesh) = self.renderer.get_mesh(SPHERE_MESH) else {
            return;
        };

        // ctx is in physical px; bursts were recorded in logical px.
        let logical_w = ctx.width as f32 / ctx.scale_factor;
        let logical_h = ctx.height as f32 / ctx.scale_factor;
        let (view, proj, eye) = camera(logical_w, logical_h);
        let cam_uniform = seimei::CameraUniform {
            view_proj: (proj * view).to_cols_array_2d(),
            view: view.to_cols_array_2d(),
            position: [eye.x, eye.y, eye.z, 1.0],
            clip_min: [0.0; 4],
            clip_max: [0.0; 4],
            // seimei 0.3 appended fog / fx / skin / resolution slots that
            // the murakumo WGSL never reads; zero is "off" for all of them.
            ..bytemuck::Zeroable::zeroed()
        };
        self.mat_pass.update_camera(ctx.queue, &cam_uniform, self.started_at.elapsed().as_secs_f32());

        // Material params are global per material, so two triggers on
        // the same material with different hues: last one wins.
        for p in [&cfg.mouse, &cfg.right, &cfg.double, &cfg.key] {
            if p.render_mode != FxRenderMode::Effects3D {
                continue;
            }
            let mat = p.material_index as usize;
            if let Some(Some(hue_slot)) = HUE_PARAM_INDEX.get(mat).copied() {
                self.mat_pass.set_param(mat, hue_slot as usize, p.hue_3d);
            }
        }
        self.mat_pass.upload_params(ctx.queue);

        let draws: Vec<murakumo::MaterialDraw> = state
            .bursts
            .iter()
            .map(|b| {
                let world = glam::vec3(
                    (b.pos.0 - logical_w / 2.0) / WORLD_PX_PER_UNIT,
                    (logical_h / 2.0 - b.pos.1) / WORLD_PX_PER_UNIT,
                    b.z,
                );
                // Spinning about a random axis is what sells "3D ball,
                // not a sticker" as the procedural pattern sweeps across.
                let rot = glam::Quat::from_axis_angle(glam::Vec3::from(b.rot_axis), b.angle());
                let radius = (b.radius * b.scale_curve()).max(MIN_RADIUS);
                let model = glam::Mat4::from_scale_rotation_translation(glam::Vec3::splat(radius), rot, world);
                let alpha = (b.alpha() * b.opacity).clamp(0.0, 1.0);
                murakumo::MaterialDraw {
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
                }
            })
            .collect();

        let mut pass = ctx.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("hanabifx-3d"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: ctx.surface_view,
                resolve_target: None,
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
        });
        self.mat_pass.render(ctx.device, ctx.queue, &mut pass, &draws);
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
