//! Big-endian reads from a font file's bytes, each checked: `None` past the end, never a panic.

/// A view of some bytes; every read is checked against its end.
#[derive(Clone, Copy)]
pub(super) struct Bytes<'a>(pub(super) &'a [u8]);

impl<'a> Bytes<'a> {
    pub(super) fn len(self) -> usize {
        self.0.len()
    }

    pub(super) fn u8(self, at: usize) -> Option<u8> {
        self.0.get(at).copied()
    }

    pub(super) fn u16(self, at: usize) -> Option<u16> {
        let b = self.0.get(at..at.checked_add(2)?)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    }

    pub(super) fn i16(self, at: usize) -> Option<i16> {
        self.u16(at).map(|v| v as i16)
    }

    pub(super) fn u24(self, at: usize) -> Option<u32> {
        let b = self.0.get(at..at.checked_add(3)?)?;
        Some(u32::from_be_bytes([0, b[0], b[1], b[2]]))
    }

    pub(super) fn u32(self, at: usize) -> Option<u32> {
        let b = self.0.get(at..at.checked_add(4)?)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub(super) fn i32(self, at: usize) -> Option<i32> {
        self.u32(at).map(|v| v as i32)
    }

    /// `len` bytes from `at`.
    pub(super) fn slice(self, at: usize, len: usize) -> Option<Bytes<'a>> {
        self.0.get(at..at.checked_add(len)?).map(Bytes)
    }

    /// Everything from `at` to the end.
    pub(super) fn from(self, at: usize) -> Option<Bytes<'a>> {
        self.0.get(at..).map(Bytes)
    }
}
