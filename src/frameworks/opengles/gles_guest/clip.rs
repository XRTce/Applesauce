/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
//! Clip large client-array triangles before Apple's OpenGL ES rasterizer.
//! The software renderer drops parts of triangles crossing the viewport,
//! including the sky and terrain in the two Gameloft titles.
use super::*;

const VIEWPORT_INSET: f64 = 0.9997;

type Matrix = [f64; 16];
fn transform(m: &Matrix, p: [f64; 4]) -> [f64; 4] {
    std::array::from_fn(|i| m[i] * p[0] + m[4 + i] * p[1] + m[8 + i] * p[2] + m[12 + i] * p[3])
}

#[derive(Clone, Copy, Default)]
struct Vertex {
    clip: [f64; 4],
    weights: [f64; 3],
}
impl Vertex {
    fn distance(self, plane: usize) -> f64 {
        // Stay just inside the viewport after the driver rounds to float.
        let margin = if plane < 4 { VIEWPORT_INSET } else { 1.0 };
        self.clip[3] * margin
            + if plane % 2 == 0 {
                self.clip[plane / 2]
            } else {
                -self.clip[plane / 2]
            }
    }
    fn lerp(self, b: Self, t: f64) -> Self {
        Self {
            clip: std::array::from_fn(|i| self.clip[i] + t * (b.clip[i] - self.clip[i])),
            weights: std::array::from_fn(|i| {
                self.weights[i] + t * (b.weights[i] - self.weights[i])
            }),
        }
    }
}

// Sutherland-Hodgman in homogeneous coordinates. A triangle gains at most
// one vertex per plane. Carry barycentric weights for all guest attributes.
fn clip_triangle(points: [[f64; 4]; 3], mut emit: impl FnMut([f64; 3])) {
    // Most small triangles lie entirely inside or outside one plane.
    let masks = points.map(|[x, y, z, w]| {
        let bound = w * VIEWPORT_INSET;
        (x < -bound) as u8
            | (((x > bound) as u8) << 1)
            | (((y < -bound) as u8) << 2)
            | (((y > bound) as u8) << 3)
            | (((z < -w) as u8) << 4)
            | (((z > w) as u8) << 5)
    });
    if masks[0] & masks[1] & masks[2] != 0 {
        return;
    }
    let planes = masks[0] | masks[1] | masks[2];
    if planes == 0 {
        emit([1., 0., 0.]);
        emit([0., 1., 0.]);
        emit([0., 0., 1.]);
        return;
    }
    let mut a = [Vertex::default(); 9];
    let mut b = a;
    for i in 0..3 {
        a[i].clip = points[i];
        a[i].weights[i] = 1.;
    }
    let mut len = 3;
    for plane in [4, 5, 0, 1, 2, 3] {
        if planes & (1 << plane) == 0 {
            continue;
        }
        let mut prev = a[len - 1];
        let mut d = prev.distance(plane);
        let mut n = 0;
        for &v in &a[..len] {
            let next = v.distance(plane);
            if (d < 0. && next > 0.) || (d > 0. && next < 0.) {
                b[n] = prev.lerp(v, d / (d - next));
                n += 1;
            }
            if next >= 0. {
                b[n] = v;
                n += 1;
            }
            prev = v;
            d = next;
        }
        if n < 3 {
            return;
        }
        len = n;
        std::mem::swap(&mut a, &mut b);
    }
    for i in 2..len {
        for k in [0, i - 1, i] {
            emit(a[k].weights);
        }
    }
}

#[derive(Clone, Copy)]
struct ArrayPointer {
    pointer: u32,
    size: GLint,
    type_: GLenum,
    stride: GLsizei,
    normalized: GLboolean,
}

unsafe fn integer(g: &mut dyn GLES, key: GLenum) -> GLint {
    let mut result = 0;
    g.GetIntegerv(key, &mut result);
    result
}

unsafe fn fixed(g: &mut dyn GLES, mem: &Mem, attr: Attribute) -> Option<ArrayPointer> {
    use gles11::*;
    let (binding, ptr, size, ty, stride) = match attr {
        Attribute::Position => (
            VERTEX_ARRAY_BUFFER_BINDING,
            VERTEX_ARRAY_POINTER,
            Some(VERTEX_ARRAY_SIZE),
            VERTEX_ARRAY_TYPE,
            VERTEX_ARRAY_STRIDE,
        ),
        Attribute::Color => (
            COLOR_ARRAY_BUFFER_BINDING,
            COLOR_ARRAY_POINTER,
            Some(COLOR_ARRAY_SIZE),
            COLOR_ARRAY_TYPE,
            COLOR_ARRAY_STRIDE,
        ),
        Attribute::Normal => (
            NORMAL_ARRAY_BUFFER_BINDING,
            NORMAL_ARRAY_POINTER,
            None,
            NORMAL_ARRAY_TYPE,
            NORMAL_ARRAY_STRIDE,
        ),
        Attribute::Texture(_) => (
            TEXTURE_COORD_ARRAY_BUFFER_BINDING,
            TEXTURE_COORD_ARRAY_POINTER,
            Some(TEXTURE_COORD_ARRAY_SIZE),
            TEXTURE_COORD_ARRAY_TYPE,
            TEXTURE_COORD_ARRAY_STRIDE,
        ),
        Attribute::Generic(_) => return None,
    };
    if integer(g, binding) != 0 {
        return None;
    }
    let mut p = std::ptr::null();
    g.GetPointerv(ptr, &mut p);
    if !mem.is_host_ptr_in_guest_mem(p) {
        return None;
    }
    Some(ArrayPointer {
        pointer: mem.host_ptr_to_guest_ptr(p).to_bits(),
        size: size.map_or(3, |key| integer(g, key)),
        type_: integer(g, ty) as GLenum,
        stride: integer(g, stride),
        normalized: 0,
    })
}

#[derive(Clone, Copy)]
enum Attribute {
    Position,
    Normal,
    Color,
    Texture(u32),
    Generic(u32),
}
impl Attribute {
    unsafe fn set(self, g: &mut dyn GLES, p: ArrayPointer, ptr: *const GLvoid) {
        match self {
            Self::Position => g.VertexPointer(p.size, p.type_, p.stride, ptr),
            Self::Normal => g.NormalPointer(p.type_, p.stride, ptr),
            Self::Color => g.ColorPointer(p.size, p.type_, p.stride, ptr),
            Self::Texture(unit) => {
                g.ClientActiveTexture(gles11::TEXTURE0 + unit);
                g.TexCoordPointer(p.size, p.type_, p.stride, ptr)
            }
            Self::Generic(i) => {
                g.VertexAttribPointer(i, p.size, p.type_, p.normalized, p.stride, ptr)
            }
        }
    }
}

pub(super) unsafe fn draw(
    g: &mut dyn GLES,
    mem: &Mem,
    indices: ConstVoidPtr,
    count: i32,
) -> Option<()> {
    if indices.is_null()
        || integer(g, gles11::ARRAY_BUFFER_BINDING) != 0
        || integer(g, ELEMENT_ARRAY_BUFFER_BINDING) != 0
    {
        return None;
    }
    let mut active = gles11::TEXTURE0;
    let es1 = g.is_native_es1();
    let mut attrs = Vec::with_capacity(6);
    let mut matrix = [0f32; 16];
    let m = if es1 {
        g.GetFloatv(gles11::PROJECTION_MATRIX, matrix.as_mut_ptr());
        if matrix[11] == 0. {
            return None;
        }
        let projection = matrix.map(f64::from);
        g.GetFloatv(gles11::MODELVIEW_MATRIX, matrix.as_mut_ptr());
        let mv = matrix.map(f64::from);
        if g.IsEnabled(gles11::VERTEX_ARRAY) == 0 {
            return None;
        }
        for (cap, attr) in [
            (gles11::VERTEX_ARRAY, Attribute::Position),
            (gles11::NORMAL_ARRAY, Attribute::Normal),
            (gles11::COLOR_ARRAY, Attribute::Color),
        ] {
            if g.IsEnabled(cap) != 0 {
                attrs.push((attr, fixed(g, mem, attr)?));
            }
        }
        active = integer(g, gles11::CLIENT_ACTIVE_TEXTURE) as GLenum;
        let units = integer(g, gles11::MAX_TEXTURE_UNITS);
        if !(1..=32).contains(&units) {
            return None;
        }
        for unit in 0..units as u32 {
            g.ClientActiveTexture(gles11::TEXTURE0 + unit);
            if g.IsEnabled(gles11::TEXTURE_COORD_ARRAY) != 0 {
                let attr = Attribute::Texture(unit);
                let pointer = fixed(g, mem, attr);
                g.ClientActiveTexture(active);
                attrs.push((attr, pointer?));
            }
        }
        g.ClientActiveTexture(active);
        let mut m = [0.; 16];
        for j in (0..16).step_by(4) {
            m[j..j + 4].copy_from_slice(&transform(&projection, mv[j..j + 4].try_into().ok()?));
        }
        m
    } else {
        let mut program = 0;
        g.GetIntegerv(0x8B8D, &mut program);
        let program = program as u32;
        if program == 0 {
            return None;
        }
        let loc = g.GetUniformLocation(program, c"WorldViewProjectionMatrix".as_ptr());
        if loc < 0 || g.GetAttribLocation(program, c"SkinWeights".as_ptr()) >= 0 {
            return None;
        }
        let pos = g
            .GetAttribLocation(program, c"Position".as_ptr())
            .max(g.GetAttribLocation(program, c"Vertex".as_ptr()));
        if pos < 0 {
            return None;
        }
        g.GetUniformfv(program, loc, matrix.as_mut_ptr());
        if matrix[3] == 0. && matrix[7] == 0. && matrix[11] == 0. {
            return None;
        }
        let count = integer(g, 0x8869); // GL_MAX_VERTEX_ATTRIBS
        if !(1..=64).contains(&count) {
            return None;
        }
        for i in 0..count as u32 {
            let query = |g: &mut dyn GLES, key| {
                let mut result = 0;
                g.GetVertexAttribiv(i, key, &mut result);
                result
            };
            if query(g, 0x8622) == 0 {
                continue;
            } // GL_VERTEX_ATTRIB_ARRAY_ENABLED
            if query(g, 0x889f) != 0 {
                return None;
            } // VBO
            let mut ptr = std::ptr::null_mut();
            g.GetVertexAttribPointerv(i, 0x8645, &mut ptr);
            if !mem.is_host_ptr_in_guest_mem(ptr) {
                return None;
            }
            attrs.push((
                Attribute::Generic(i),
                ArrayPointer {
                    pointer: mem.host_ptr_to_guest_ptr(ptr).to_bits(),
                    size: query(g, 0x8623),
                    stride: query(g, 0x8624),
                    type_: query(g, 0x8625) as GLenum,
                    normalized: query(g, 0x886a) as GLboolean,
                },
            ));
        }
        let i = attrs
            .iter()
            .position(|(a, _)| matches!(a,Attribute::Generic(idx) if *idx==pos as u32))?;
        attrs.swap(0, i);
        matrix.map(f64::from)
    };
    let p = attrs.first()?.1;
    if p.size != 3 || p.type_ != gles11::FLOAT || p.stride < 12 || p.stride > 128 {
        return None;
    }
    // Modern Combat 2 can place a UV pair before the position.
    let base_pointer = attrs.iter().map(|(_, v)| v.pointer).min()?;
    let position_offset = (p.pointer - base_pointer) as usize;
    let stride = p.stride as usize;
    // Only interleaved, CPU-backed arrays with float positions and packed attributes.
    for &(_, v) in &attrs {
        let offset = v.pointer.checked_sub(base_pointer)? as usize;
        let width = match v.type_ {
            gles11::FLOAT => 4,
            gles11::UNSIGNED_BYTE | gles11::BYTE => 1,
            gles11::SHORT => 2,
            _ => return None,
        };
        if v.pointer < mem.null_segment_size()
            || v.stride != p.stride
            || !(1..=4).contains(&v.size)
            || offset + width * v.size as usize > stride
        {
            return None;
        }
    }
    let ix = mem
        .get_bytes_fallible(indices, count as u32 * 2)?
        .get(..count as usize * 2)?;
    let index = |i: usize| u16::from_le_bytes([ix[i * 2], ix[i * 2 + 1]]) as usize;
    let max = (0..count as usize).map(index).max()?;
    let bytes = mem.get_bytes_fallible(
        ConstVoidPtr::from_bits(base_pointer),
        ((max + 1) * stride) as u32,
    )?;
    let read = |i| f32::from_le_bytes(bytes[i..i + 4].try_into().unwrap()) as f64;
    let mut output = Vec::with_capacity(count as usize * stride);
    for i in (0..count as usize).step_by(3) {
        let offsets = [i, i + 1, i + 2].map(|j| index(j) * stride);
        let points = offsets.map(|start| {
            let j = start + position_offset;
            transform(&m, [read(j), read(j + 4), read(j + 8), 1.])
        });
        if points.iter().flatten().any(|f| !f.is_finite()) {
            return None;
        }
        clip_triangle(points, |weights| {
            if let Some(k) = weights.iter().position(|&w| w == 1.) {
                let j = offsets[k];
                output.extend_from_slice(&bytes[j..j + stride]);
                return;
            }
            let base = output.len();
            output.resize(base + stride, 0);
            for &(_, v) in &attrs {
                let mut j = (v.pointer - base_pointer) as usize;
                for _ in 0..v.size {
                    let blend =
                        |a: f64, b: f64, c: f64| a * weights[0] + b * weights[1] + c * weights[2];
                    if v.type_ == gles11::FLOAT {
                        let [a, b, c] = offsets.map(|o| read(o + j));
                        output[base + j..base + j + 4]
                            .copy_from_slice(&(blend(a, b, c) as f32).to_le_bytes());
                        j += 4;
                    } else if v.type_ == gles11::SHORT {
                        let [a, b, c] = offsets
                            .map(|o| i16::from_le_bytes([bytes[o + j], bytes[o + j + 1]]) as f64);
                        output[base + j..base + j + 2]
                            .copy_from_slice(&(blend(a, b, c).round() as i16).to_le_bytes());
                        j += 2;
                    } else if v.type_ == gles11::BYTE {
                        let [a, b, c] = offsets.map(|o| bytes[o + j] as i8 as f64);
                        output[base + j] = blend(a, b, c).round() as i8 as u8;
                        j += 1;
                    } else {
                        let [a, b, c] = offsets.map(|o| bytes[o + j] as f64);
                        output[base + j] = blend(a, b, c).round() as u8;
                        j += 1;
                    }
                }
            }
        });
    }
    if !output.is_empty() {
        for &(k, v) in &attrs {
            k.set(
                g,
                v,
                output
                    .as_ptr()
                    .add((v.pointer - base_pointer) as usize)
                    .cast(),
            );
        }
        g.DrawArrays(gles11::TRIANGLES, 0, (output.len() / stride) as i32);
        for &(k, v) in &attrs {
            k.set(
                g,
                v,
                mem.ptr_at(ConstPtr::<u8>::from_bits(v.pointer), 1).cast(),
            );
        }
        if es1 {
            g.ClientActiveTexture(active);
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_visible_vertices_and_rejects_hidden_triangles() {
        let mut weights = Vec::new();
        let triangle = [[0., 0., 0., 1.], [0.5, 0., 0., 1.], [0., 0.5, 0., 1.]];
        clip_triangle(triangle, |w| weights.push(w));
        assert_eq!(weights, [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
        for w in [-1., 1.] {
            clip_triangle(triangle.map(|[x, y, _, _]| [x, y, 2., w]), |_| {
                panic!("outside")
            });
        }
    }

    #[test]
    fn clipped_vertices_reconstruct_inside_the_viewport() {
        let triangle = [[-4., -0.5, 0., 2.], [3., -0.5, 0., 1.], [0., 2., -3., -1.]];
        let mut count = 0;
        clip_triangle(triangle, |w| {
            assert!((w.iter().sum::<f64>() - 1.).abs() < 1e-10);
            let p: [f64; 4] = std::array::from_fn(|i| (0..3).map(|k| w[k] * triangle[k][i]).sum());
            assert!(p[3] > 0. && p[..3].iter().all(|v| v.abs() <= p[3] + 1e-10));
            count += 1;
        });
        assert!(count >= 3 && count % 3 == 0);
    }
}
