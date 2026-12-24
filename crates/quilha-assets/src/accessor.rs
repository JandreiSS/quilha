//! Bounds-checked accessor reading. The `gltf` crate's readers slice without
//! checking, so they are not used.

use std::ops::Range;

use gltf::json::accessor::{Accessor, ComponentType, Type};
use gltf::json::validation::{Checked, USize64};
use gltf::json::{Index, Root, buffer};

use crate::error::{Fail, malformed, unsupported};
use crate::source::Resolver;

/// Buffers and views of a document; buffers are loaded when first used.
pub(crate) struct Buffers<'a> {
    root: &'a Root,
    loaded: Vec<Option<Vec<u8>>>,
    bin: Option<Vec<u8>>,
    pub(crate) resolver: Resolver<'a>,
}

/// An accessor's elements, tightly packed, with sparse values applied.
pub(crate) struct Elements {
    pub(crate) bytes: Vec<u8>,
    pub(crate) component: ComponentType,
}

fn size(value: USize64) -> Result<usize, Fail> {
    usize::try_from(value.0).map_err(|_| malformed("a size or offset is too large"))
}

/// Range of `count` elements of `elem` bytes, `stride` apart, within `len` bytes.
fn span(
    offset: usize,
    stride: usize,
    count: usize,
    elem: usize,
    len: usize,
) -> Result<Range<usize>, Fail> {
    count
        .checked_sub(1)
        .and_then(|n| n.checked_mul(stride))
        .and_then(|n| n.checked_add(elem))
        .and_then(|n| n.checked_add(offset))
        .filter(|&end| end <= len)
        .map(|end| offset..end)
        .ok_or_else(|| malformed("an accessor reaches outside its buffer view"))
}

impl<'a> Buffers<'a> {
    pub(crate) fn new(root: &'a Root, bin: Option<Vec<u8>>, resolver: Resolver<'a>) -> Self {
        Self {
            root,
            loaded: vec![None; root.buffers.len()],
            bin,
            resolver,
        }
    }

    fn load(&mut self, index: usize) -> Result<(), Fail> {
        let buffer: &buffer::Buffer = self
            .root
            .buffers
            .get(index)
            .ok_or_else(|| malformed(format!("buffer {index} does not exist")))?;
        if self.loaded[index].is_some() {
            return Ok(());
        }
        let length = size(buffer.byte_length)?;
        let mut bytes = match &buffer.uri {
            Some(uri) => self.resolver.load(uri)?,
            None if index == 0 => self
                .bin
                .take()
                .ok_or_else(|| malformed("buffer 0 has no URI and the file has no binary chunk"))?,
            None => return Err(malformed(format!("buffer {index} has no URI"))),
        };
        if bytes.len() < length {
            return Err(malformed(format!(
                "buffer {index} is truncated: {length} bytes declared, {} found",
                bytes.len()
            )));
        }
        bytes.truncate(length);
        self.loaded[index] = Some(bytes);
        Ok(())
    }

    /// The bytes of a buffer view and its stride.
    pub(crate) fn view(
        &mut self,
        index: Index<buffer::View>,
    ) -> Result<(&[u8], Option<usize>), Fail> {
        let view = self
            .root
            .get(index)
            .ok_or_else(|| malformed(format!("buffer view {index} does not exist")))?;
        let buffer = view.buffer.value();
        self.load(buffer)?;
        let start = size(view.byte_offset.unwrap_or_default())?;
        let length = size(view.byte_length)?;
        let bytes = self.loaded[buffer].as_deref().unwrap_or_default();
        let bytes = start
            .checked_add(length)
            .and_then(|end| bytes.get(start..end))
            .ok_or_else(|| malformed(format!("buffer view {index} reaches outside its buffer")))?;
        // A stride of zero is invalid but harmless: tightly packed.
        Ok((bytes, view.byte_stride.map(|s| s.0).filter(|&s| s != 0)))
    }

    pub(crate) fn accessor(&self, index: Index<Accessor>) -> Result<&'a Accessor, Fail> {
        self.root
            .get(index)
            .ok_or_else(|| malformed(format!("accessor {index} does not exist")))
    }

    /// Reads an accessor after checking its type and that it has at most
    /// `max_count` elements.
    pub(crate) fn read(
        &mut self,
        index: Index<Accessor>,
        what: &str,
        dimensions: Type,
        allowed: &[ComponentType],
        max_count: usize,
    ) -> Result<Elements, Fail> {
        let accessor = self.accessor(index)?;
        let (Checked::Valid(component), Checked::Valid(found)) =
            (accessor.component_type, accessor.type_)
        else {
            return Err(malformed(format!("accessor {index} has an unknown type")));
        };
        let component = component.0;
        if found != dimensions || !allowed.contains(&component) {
            return Err(malformed(format!(
                "{what} (accessor {index}) has type {found:?} of {component:?}, which is not \
                 allowed there"
            )));
        }
        let count = size(accessor.count)?;
        if count == 0 {
            return Err(malformed(format!("accessor {index} is empty")));
        }
        if count > max_count {
            return Err(unsupported(format!(
                "the model is too large (accessor {index} has {count} elements); simplify or split it"
            )));
        }
        let elem = component.size() * dimensions.multiplicity();

        let mut bytes = vec![0; count * elem];
        if let Some(view) = accessor.buffer_view {
            let offset = size(accessor.byte_offset.unwrap_or_default())?;
            let (data, stride) = self.view(view)?;
            let stride = stride.unwrap_or(elem);
            if stride < elem {
                return Err(malformed(format!(
                    "buffer view {view} has a stride smaller than its elements"
                )));
            }
            let data = &data[span(offset, stride, count, elem, data.len())?];
            for (out, chunk) in bytes.chunks_exact_mut(elem).zip(data.chunks(stride)) {
                out.copy_from_slice(&chunk[..elem]);
            }
        }

        if let Some(sparse) = &accessor.sparse {
            let changed = size(sparse.count)?;
            if changed == 0 || changed > count {
                return Err(malformed(format!(
                    "accessor {index} has a bad sparse count"
                )));
            }
            let Checked::Valid(index_type) = sparse.indices.component_type else {
                return Err(malformed("a sparse index has an unknown type"));
            };
            let width = index_type.0.size();
            let offset = size(sparse.indices.byte_offset)?;
            let (data, _) = self.view(sparse.indices.buffer_view)?;
            let targets: Vec<usize> = data[span(offset, width, changed, width, data.len())?]
                .chunks_exact(width)
                .map(|c| unsigned(c) as usize)
                .collect();
            let offset = size(sparse.values.byte_offset)?;
            let (data, _) = self.view(sparse.values.buffer_view)?;
            let values = &data[span(offset, elem, changed, elem, data.len())?];
            for (&target, value) in targets.iter().zip(values.chunks_exact(elem)) {
                if target >= count {
                    return Err(malformed("a sparse index is out of range"));
                }
                bytes[target * elem..][..elem].copy_from_slice(value);
            }
        }
        Ok(Elements { bytes, component })
    }

    /// Like [`read`](Self::read), for finite numbers. Integers must be
    /// normalized: they become fractions of the largest one.
    pub(crate) fn floats<const N: usize>(
        &mut self,
        index: Index<Accessor>,
        what: &str,
        dimensions: Type,
        allowed: &[ComponentType],
        max_count: usize,
    ) -> Result<Vec<[f32; N]>, Fail> {
        let data = self.read(index, what, dimensions, allowed, max_count)?;
        if data.component != ComponentType::F32 && !self.accessor(index)?.normalized {
            return Err(malformed(format!(
                "{what} (accessor {index}) has integers that are not normalized"
            )));
        }
        let width = data.component.size();
        let values: Vec<[f32; N]> = data
            .bytes
            .chunks_exact(N * width)
            .map(|element| {
                std::array::from_fn(|i| float(data.component, &element[i * width..][..width]))
            })
            .collect();
        if !values.as_flattened().iter().all(|value| value.is_finite()) {
            return Err(malformed(format!(
                "{what} (accessor {index}) is infinite or not a number"
            )));
        }
        Ok(values)
    }
}

fn float(component: ComponentType, bytes: &[u8]) -> f32 {
    let bits = unsigned(bytes);
    match component {
        ComponentType::F32 => f32::from_bits(bits),
        ComponentType::U8 => bits as f32 / 255.0,
        ComponentType::U16 => bits as f32 / 65535.0,
        ComponentType::U32 => bits as f32 / u32::MAX as f32,
        // The lowest one is a little below -1.
        ComponentType::I8 => (f32::from(bits as u8 as i8) / 127.0).max(-1.0),
        ComponentType::I16 => (f32::from(bits as u16 as i16) / 32767.0).max(-1.0),
    }
}

/// Little-endian unsigned integer of up to four bytes.
pub(crate) fn unsigned(bytes: &[u8]) -> u32 {
    bytes.iter().rev().fold(0, |n, &b| n << 8 | u32::from(b))
}
