//! CPU→GPU chunk yükleme kararı (görünürlük + dirty).
//!
//! KARAR S1.1: görünüre **giriş** koşulsuz tam blit. Rect yalnız sürekli
//! görünürken. Uyku `dirty` INVALID yapar; giriş tam blit kaçırılmış gen'i kapatır.

use crate::chunk::{Chunk, CHUNK_SIZE};
use crate::world::DirtyRect;

/// Bir chunk için bu karede ne yüklenmeli.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChunkUploadKind {
    Skip,
    Full,
    DirtyRect {
        min_x: u8,
        min_y: u8,
        max_x: u8,
        max_y: u8,
    },
}

impl ChunkUploadKind {
    /// `entered_visible`: bu kare görünür, önceki karede değildi.
    pub fn decide(
        entered_visible: bool,
        dirty: DirtyRect,
        dirty_gen: u32,
        last_dirty_gen: u32,
    ) -> Self {
        if entered_visible {
            return Self::Full;
        }
        if dirty.valid && last_dirty_gen != dirty_gen {
            return Self::DirtyRect {
                min_x: dirty.min_x,
                min_y: dirty.min_y,
                max_x: dirty.max_x,
                max_y: dirty.max_y,
            };
        }
        Self::Skip
    }

    pub fn is_skip(self) -> bool {
        matches!(self, Self::Skip)
    }

    /// Y-flip'li yazım: `Chunk::write_rgba_rect_into_chunk`.
    pub fn blit(self, chunk: &Chunk, buf: &mut [u8]) {
        match self {
            Self::Skip => {}
            Self::Full => {
                chunk.write_rgba_rect_into_chunk(0, 0, CHUNK_SIZE - 1, CHUNK_SIZE - 1, buf);
            }
            Self::DirtyRect {
                min_x,
                min_y,
                max_x,
                max_y,
            } => {
                chunk.write_rgba_rect_into_chunk(
                    min_x as usize,
                    min_y as usize,
                    max_x as usize,
                    max_y as usize,
                    buf,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ChunkUploadKind;
    use crate::world::DirtyRect;

    #[test]
    fn enter_visible_is_full_even_when_dirty_invalid() {
        let kind = ChunkUploadKind::decide(true, DirtyRect::INVALID, 0, 0);
        assert_eq!(kind, ChunkUploadKind::Full);
    }

    #[test]
    fn stay_visible_invalid_dirty_skips() {
        let kind = ChunkUploadKind::decide(false, DirtyRect::INVALID, 99, 10);
        assert_eq!(kind, ChunkUploadKind::Skip);
    }

    #[test]
    fn stay_visible_valid_gen_mismatch_is_rect() {
        let dirty = DirtyRect {
            min_x: 1,
            min_y: 2,
            max_x: 3,
            max_y: 4,
            valid: true,
        };
        let kind = ChunkUploadKind::decide(false, dirty, 5, 4);
        assert_eq!(
            kind,
            ChunkUploadKind::DirtyRect {
                min_x: 1,
                min_y: 2,
                max_x: 3,
                max_y: 4,
            }
        );
    }

    #[test]
    fn stay_visible_matching_gen_skips() {
        let kind = ChunkUploadKind::decide(false, DirtyRect::FULL, 3, 3);
        assert_eq!(kind, ChunkUploadKind::Skip);
    }
}
