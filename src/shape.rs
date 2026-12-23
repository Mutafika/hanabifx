//! マテリアルを貼る形。 どれも原点を中心に半径 1 くらいで、 生える物 (`Gem`・`Pillar`) だけ
//! 根元が原点。

use seimei::math::Vec3D;
use seimei::{Point3, RenderMesh, Vertex};

use crate::math::{add, hash, length, scale, sub, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// 体積の模様 (炎や煙) を入れる球。
    Ball,
    /// 割れたガラスのかけら。
    Shard(u8),
    /// 先の尖った六角の結晶。
    Gem(u8),
    /// 氷のかけら。
    Chunk(u8),
    /// 岩。
    Boulder(u8),
    /// 地面から突き出る岩の柱。
    Pillar(u8),
    /// 六角ナット。
    Nut,
    Heart,
    /// 地面に伏せた半球。
    Dome,
    Cube,
    /// こちらを向いた正方形の板。
    Card,
    /// 揺れる幕。
    Curtain,
}

/// 同じ種類の中の形違いの数。
pub const VARIANTS: u8 = 4;

type Triangle = [Vec3; 3];

impl Shape {
    pub fn all() -> impl Iterator<Item = Shape> {
        use Shape::*;
        let varied = [Shard as fn(u8) -> Shape, Gem, Chunk, Boulder, Pillar];
        let plain = [Ball, Nut, Heart, Dome, Cube, Card, Curtain];
        varied.into_iter().flat_map(|of| (0..VARIANTS).map(of)).chain(plain)
    }

    /// seimei に登録する名前。
    pub fn key(self) -> String {
        format!("{self:?}")
    }

    /// 同じ種類の、 `pick` 番目の形違い。
    pub fn variant(self, pick: u32) -> Shape {
        let v = (pick % u32::from(VARIANTS)) as u8;
        match self {
            Shape::Shard(_) => Shape::Shard(v),
            Shape::Gem(_) => Shape::Gem(v),
            Shape::Chunk(_) => Shape::Chunk(v),
            Shape::Boulder(_) => Shape::Boulder(v),
            Shape::Pillar(_) => Shape::Pillar(v),
            plain => plain,
        }
    }

    pub fn mesh(self) -> RenderMesh {
        match self {
            Shape::Ball => seimei::procedural::icosphere(1.0, 2),
            Shape::Shard(v) => shard(v.into()),
            Shape::Gem(v) => gem(v.into()),
            Shape::Chunk(v) => chunk(v.into()),
            Shape::Boulder(v) => seimei::procedural::rock(1.0, 2, 0.9, 3.7 + 5.3 * f32::from(v)),
            Shape::Pillar(v) => pillar(v.into()),
            Shape::Nut => nut(),
            Shape::Heart => heart(),
            Shape::Dome => two_sided(dome()),
            Shape::Cube => two_sided(seimei::procedural::cube(2.0)),
            Shape::Card => sheet(1, 1, |u, v| [2.0 * u - 1.0, 1.0 - 2.0 * v, 0.0]),
            Shape::Curtain => sheet(CURTAIN_FOLDS * 12, 6, |u, v| {
                let sway = (u * std::f32::consts::TAU * CURTAIN_FOLDS as f32 * 0.5).sin();
                // 下ほど大きく揺れる。
                [2.0 * u - 1.0, 0.36 * (1.0 - 2.0 * v) + 0.07 * sway * (0.4 + v), 0.2 * sway]
            }),
        }
    }
}

const CURTAIN_FOLDS: u32 = 5;

fn point(p: Vec3) -> Point3 {
    Point3::new_f32(p[0], p[1], p[2])
}

fn normal(n: Vec3) -> Vec3D {
    Vec3D::new_f32(n[0], n[1], n[2])
}

fn unit(v: Vec3) -> Vec3 {
    scale(v, 1.0 / length(v).max(1e-6))
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// 角の立った面で組む。 `outward` は三角形の真ん中から見た外の向きで、 裏返しに渡された
/// 三角形はここで直す。
fn faceted(triangles: impl IntoIterator<Item = Triangle>, outward: impl Fn(Vec3) -> Vec3) -> RenderMesh {
    let mut mesh = RenderMesh::new();
    for [a, mut b, mut c] in triangles {
        let mut n = unit(cross(sub(b, a), sub(c, a)));
        let middle = scale(add(a, add(b, c)), 1.0 / 3.0);
        if dot(n, outward(middle)) < 0.0 {
            (b, c) = (c, b);
            n = scale(n, -1.0);
        }
        let [a, b, c] = [a, b, c].map(|p| mesh.add_vertex(Vertex::with_uv(point(p), normal(n), [0.5, 0.5])));
        mesh.add_triangle(a, b, c);
    }
    mesh
}

/// `(u, v)` = 0..1 (v は下向き) を位置にする 1 枚の布。
fn sheet(columns: u32, rows: u32, place: impl Fn(f32, f32) -> Vec3) -> RenderMesh {
    let mut mesh = RenderMesh::new();
    for j in 0..=rows {
        for i in 0..=columns {
            let (u, v) = (i as f32 / columns as f32, j as f32 / rows as f32);
            mesh.add_vertex(Vertex::with_uv(point(place(u, v)), normal([0.0, 0.0, 1.0]), [u, v]));
        }
    }
    for j in 0..rows {
        for i in 0..columns {
            let a = j * (columns + 1) + i;
            let below = a + columns + 1;
            mesh.add_quad(a, below, below + 1, a + 1);
        }
    }
    mesh
}

/// 透ける物の、 向こう側の内面も見えるようにする。 奥の面を先に描く。
fn two_sided(outside: RenderMesh) -> RenderMesh {
    let mut mesh = RenderMesh::new();
    for v in &outside.vertices {
        mesh.add_vertex(Vertex::with_uv(v.position, Vec3D::new(-v.normal.x, -v.normal.y, -v.normal.z), v.uv));
    }
    for t in outside.indices.chunks_exact(3) {
        mesh.add_triangle(t[0], t[2], t[1]);
    }
    mesh.merge(&outside);
    mesh
}

/// 多角形の柱: `low` と `high` は同じ数の点。
fn prism(low: &[Vec3], high: &[Vec3]) -> Vec<Triangle> {
    (0..low.len())
        .flat_map(|i| {
            let j = (i + 1) % low.len();
            [[low[i], low[j], high[j]], [low[i], high[j], high[i]]]
        })
        .collect()
}

fn fan(tip: Vec3, ring: &[Vec3]) -> Vec<Triangle> {
    (0..ring.len()).map(|i| [tip, ring[i], ring[(i + 1) % ring.len()]]).collect()
}

fn ring(sides: usize, at: impl Fn(usize, f32, f32) -> Vec3) -> Vec<Vec3> {
    (0..sides)
        .map(|i| {
            let (sin, cos) = (i as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
            at(i, cos, sin)
        })
        .collect()
}

fn shard(seed: u32) -> RenderMesh {
    const THICK: f32 = 0.07;
    let sides = 3 + seed as usize % 2;
    let edge = |z: f32| {
        ring(sides, |i, cos, sin| {
            let r = 0.55 + 0.75 * hash(seed + 11, i as u32);
            [cos * r, sin * r * 0.8, z]
        })
    };
    let (back, front) = (edge(-THICK), edge(THICK));
    let faces = [fan(back[0], &back), fan(front[0], &front), prism(&back, &front)].concat();
    faceted(faces.into_iter().filter(|[a, b, c]| length(cross(sub(*b, *a), sub(*c, *a))) > 1e-5), |m| {
        // 表と裏は薄い向き、 縁は横。
        if m[2].abs() > THICK * 0.99 { [0.0, 0.0, m[2]] } else { [m[0], m[1], 0.0] }
    })
}

fn gem(seed: u32) -> RenderMesh {
    let r = 0.13 + 0.05 * seed as f32 / f32::from(VARIANTS);
    let neck = |low: f32| ring(6, |i, cos, sin| [cos * r, low - 0.05 * hash(seed + 21, i as u32), sin * r]);
    let foot = ring(6, |_, cos, sin| [cos * r * 0.8, 0.0, sin * r * 0.8]);
    let neck = neck(0.72);
    // 先は真ん中から少しずれる。
    let tip = [r * 0.35 * (hash(seed, 1) - 0.5), 1.0, r * 0.35 * (hash(seed, 2) - 0.5)];
    faceted([prism(&foot, &neck), fan(tip, &neck)].concat(), |m| [m[0], 0.0, m[2]])
}

fn pillar(seed: u32) -> RenderMesh {
    let layer = |k: u32, y: f32, r: f32| {
        ring(7, |i, cos, sin| {
            let r = r * (0.75 + 0.5 * hash(seed * 7 + k, i as u32));
            [cos * r, y + if k == 0 { 0.0 } else { 0.10 * (hash(seed * 5 + k, i as u32) - 0.5) }, sin * r]
        })
    };
    let layers = [layer(0, 0.0, 0.34), layer(1, 0.35, 0.29), layer(2, 0.7, 0.20), layer(3, 0.92, 0.10)];
    let mut faces: Vec<_> = layers.windows(2).flat_map(|w| prism(&w[0], &w[1])).collect();
    faces.extend(fan([0.03, 1.0, 0.0], &layers[3]));
    faceted(faces, |m| [m[0], 0.02, m[2]])
}

/// 球面を三角形で覆う。
fn globe(subdivisions: u32) -> Vec<Triangle> {
    let mesh = seimei::procedural::icosphere(1.0, subdivisions);
    let at = |i: u32| {
        let [x, y, z] = mesh.gpu_vertices()[i as usize].position;
        [x, y, z]
    };
    let corners: Vec<Vec3> = (0..mesh.vertices.len() as u32).map(at).collect();
    mesh.indices.chunks_exact(3).map(|t| [0, 1, 2].map(|k| corners[t[k] as usize])).collect()
}

fn chunk(seed: u32) -> RenderMesh {
    let bump = |p: Vec3| {
        let key = |c: f32| ((c + 2.0) * 100.0).round() as u32;
        let r = 0.62 + 0.45 * hash(key(p[0]) * 401 + key(p[1]), key(p[2]) + seed * 977);
        [p[0] * r, p[1] * r * 0.8, p[2] * r]
    };
    faceted(globe(0).into_iter().map(|t| t.map(bump)), |m| m)
}

fn nut() -> RenderMesh {
    const STEPS: usize = 36;
    const HOLE: f32 = 0.55;
    const HALF: f32 = 0.38;
    // 六角形の縁までの距離。
    let hex = |cos: f32, sin: f32| {
        let a = sin.atan2(cos).rem_euclid(std::f32::consts::FRAC_PI_3) - std::f32::consts::FRAC_PI_6;
        std::f32::consts::FRAC_PI_6.cos() / a.cos()
    };
    let outer = |z: f32, k: f32| ring(STEPS, |_, cos, sin| [cos * hex(cos, sin).min(k), sin * hex(cos, sin).min(k), z]);
    let inner = |z: f32| ring(STEPS, |_, cos, sin| [cos * HOLE, sin * HOLE, z]);
    // 角は面取りしてあり、 真ん中の帯だけが六角。
    let bevel = HALF * 0.72;
    let mut mesh = RenderMesh::new();
    let caps = [prism(&inner(HALF), &outer(HALF, 0.9)), prism(&inner(-HALF), &outer(-HALF, 0.9))].concat();
    mesh.merge(&faceted(caps, |m| [0.0, 0.0, m[2]]));
    let slopes = [prism(&outer(HALF, 0.9), &outer(bevel, 1.0)), prism(&outer(-HALF, 0.9), &outer(-bevel, 1.0))].concat();
    mesh.merge(&faceted(slopes, |m| [m[0], m[1], 2.0 * m[2]]));
    mesh.merge(&faceted(prism(&outer(-bevel, 1.0), &outer(bevel, 1.0)), |m| [m[0], m[1], 0.0]));
    mesh.merge(&faceted(prism(&inner(-HALF), &inner(HALF)), |m| [-m[0], -m[1], 0.0]));
    mesh
}

/// `(x² + 9/4 z² + y² - 1)³ = x² y³ + 9/80 z² y³` の表面。
fn heart() -> RenderMesh {
    let f = |[x, y, z]: Vec3| {
        let (x2, z2, y3) = (x * x, z * z, y * y * y);
        (x2 + 2.25 * z2 + y * y - 1.0).powi(3) - (x2 + 0.1125 * z2) * y3
    };
    let surface = |dir: Vec3| {
        let (mut lo, mut hi) = (0.0, 1.6);
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if f(scale(dir, mid)) < 0.0 { lo = mid } else { hi = mid }
        }
        scale(dir, lo)
    };
    let slope = |p: Vec3| {
        const E: f32 = 2e-2;
        let along = |axis: usize| {
            let (mut a, mut b) = (p, p);
            a[axis] += E;
            b[axis] -= E;
            f(a) - f(b)
        };
        unit([along(0), along(1), along(2)])
    };
    let mut mesh = RenderMesh::new();
    for t in globe(4) {
        let [a, b, c] = t.map(|dir| {
            let p = surface(dir);
            mesh.add_vertex(Vertex::with_uv(point(p), normal(slope(p)), [0.5, 0.5]))
        });
        mesh.add_triangle(a, b, c);
    }
    mesh
}

fn dome() -> RenderMesh {
    let mut mesh = sheet(48, 14, |u, v| {
        let ((sin, cos), (up, out)) = ((u * std::f32::consts::TAU).sin_cos(), ((1.0 - v) * std::f32::consts::FRAC_PI_2).sin_cos());
        [sin * out, up, cos * out]
    });
    for v in &mut mesh.vertices {
        v.normal = Vec3D::new(v.position.x, v.position.y, v.position.z);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn どの形も面が外を向き_大きさが揃っている() {
        for shape in Shape::all() {
            let mesh = shape.mesh();
            let v = mesh.gpu_vertices();
            assert!(!mesh.indices.is_empty() && mesh.indices.iter().all(|&i| (i as usize) < v.len()), "{shape:?}");
            let far = v.iter().map(|v| length(v.position)).fold(0.0, f32::max);
            assert!((0.7..=1.8).contains(&far), "{shape:?} の半径 {far}");
            for t in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|k| &v[t[k] as usize]);
                let face = cross(sub(b.position, a.position), sub(c.position, a.position));
                if length(face) < 1e-6 { continue; }
                let normals = add(a.normal, add(b.normal, c.normal));
                assert!(dot(face, normals) > 0.0, "{shape:?}: 面の表裏と法線が食い違う {t:?}");
            }
        }
    }

    #[test]
    fn 形の名前は重ならない() {
        let keys: std::collections::HashSet<_> = Shape::all().map(Shape::key).collect();
        assert_eq!(keys.len(), Shape::all().count());
    }
}
