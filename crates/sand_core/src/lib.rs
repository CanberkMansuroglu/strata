//! Falling-sand çekirdek veri yapıları.
//!
//! Bevy dahil hiçbir bağımlılığı yoktur. Sabit 16×8 chunk ızgarası (2048×1024),
//! SoA hücre dizileri, dirty rect + uyutma, `occupied` bitplane.

#![forbid(unsafe_code)]

mod chunk;
mod color;
mod material;
mod reaction;
mod rng;
mod upload;
mod world;

pub use chunk::{
    Cell, Chunk, CHUNK_CELLS, CHUNK_SIZE, FLAG_DIR_RIGHT, FLAG_DIR_SET, FLAG_MOVED, WORDS_PER_ROW,
};
pub use color::cell_rgba;
pub use material::{
    MaterialCategory, MaterialDef, MaterialId, MaterialTable, ACID, ALL_MATERIALS, EMPTY, FIRE,
    FIRE_LIFETIME, ICE, LAVA, MATERIALS, OIL, SAND, SMOKE, SMOKE_LIFETIME, STEAM, STEAM_LIFETIME,
    STONE, WATER, WOOD,
};
pub use reaction::{
    is_reactant, lookup as lookup_reaction, spent as reaction_spent, ReactionRule, ACID_CONSUME_P,
    ACID_OIL_P, ACID_SAND_P, ACID_STONE_P, LAVA_COOL_P,
};
pub use rng::positional_rand;
pub use upload::ChunkUploadKind;
pub use world::{
    ChunkMeta, DirtyRect, PixelWorld, BORDER_WAKE_PX, CHUNK_MASK, CHUNK_SHIFT, LIQUID_SETTLE_TICKS,
    SLEEP_AFTER_TICKS, WORLD_CHUNKS_X, WORLD_CHUNKS_Y, WORLD_CHUNK_COUNT, WORLD_HEIGHT,
    WORLD_WIDTH,
};
