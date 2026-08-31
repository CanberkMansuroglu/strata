//! Materyal taban rengi + hücre varyasyon baytı → RGBA.

use crate::material::{MaterialCategory, MaterialId, EMPTY, MATERIALS, SMOKE_LIFETIME};

/// KARAR: varyasyon yalnızca parlaklık; hue'ya dokunulmaz (M0 Noita dokusu).
/// Gaz: `color_var` ömür — solma. Diğerleri: `color_amp` ölçekli ± pencere.
#[inline]
pub fn cell_rgba(id: MaterialId, color_var: u8) -> [u8; 4] {
    if id == EMPTY {
        return [0, 0, 0, 0];
    }
    let def = MATERIALS.get(id);
    let delta = if def.category == MaterialCategory::Gas {
        let life = i16::from(color_var.max(1));
        let cap = i16::from(SMOKE_LIFETIME.max(1));
        life * 16 / cap - 12
    } else {
        let amp = i16::from(def.color_amp.max(1));
        (i16::from(color_var & 31) - 16) * amp / 16
    };
    [
        clamp_u8(i16::from(def.base_color[0]) + delta),
        clamp_u8(i16::from(def.base_color[1]) + delta),
        clamp_u8(i16::from(def.base_color[2]) + delta),
        255,
    ]
}

#[inline]
fn clamp_u8(v: i16) -> u8 {
    v.clamp(0, 255) as u8
}

#[cfg(test)]
mod tests {
    use super::cell_rgba;
    use crate::material::{EMPTY, SAND};

    #[test]
    fn empty_is_transparent() {
        assert_eq!(cell_rgba(EMPTY, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn sand_is_opaque() {
        assert_eq!(cell_rgba(SAND, 16)[3], 255);
    }
}
