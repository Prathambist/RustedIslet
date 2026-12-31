//! The window's colours to choose from, with Islet's names and values, and one that follows the song.

use islet_core::cover::tone_between;

/// Colours are red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub name: &'static str,
    pub back: u32,
    pub side: u32,
    pub card: u32,
    pub accent: u32,
    /// A switch that's on.
    pub on: u32,
    pub light: bool,
}

pub const ALBUM: &str = "Album";
/// How many of them are dark, which are shown in the first row.
pub const DARK: usize = 6;

const fn dark(name: &'static str, [back, side, card]: [u32; 3], accent: u32, on: u32) -> Palette {
    Palette { name, back, side, card, accent, on, light: false }
}

const fn light(name: &'static str, back: [u32; 3], accent: u32, on: u32) -> Palette {
    Palette { light: true, ..dark(name, back, accent, on) }
}

/// All of them, for a song with that colour.
pub fn all(cover: u32) -> [Palette; 11] {
    let shade = |lightness| tone_between(cover, lightness, 0.2, 0.4) & 0xFF_FFFF;
    let accent = tone_between(cover, 0.64, 0.55, 0.9) & 0xFF_FFFF;
    [
        dark("Graphite", [0x0B_0B0D, 0x12_1214, 0x1A_1A1D], 0x0A_84FF, 0x30_D158),
        dark("Midnight", [0x0A_0F1C, 0x0E_1527, 0x14_1D33], 0x5E_9EFF, 0x5E_9EFF),
        dark("Aurora", [0x0A_1013, 0x0E_161A, 0x14_2026], 0x2D_D4BF, 0x2D_D4BF),
        dark("Rosé", [0x12_0C10, 0x19_1117, 0x22_171F], 0xFF_7AA2, 0xFF_7AA2),
        dark("Ember", [0x12_0E0A, 0x19_140E, 0x23_1C14], 0xFF_B340, 0xFF_B340),
        dark(ALBUM, [shade(0.045), shade(0.065), shade(0.095)], accent, accent),
        light("Paper", [0xF5_F5F7, 0xEC_ECEF, 0xFF_FFFF], 0x0A_7AFF, 0x34_C759),
        light("Sky", [0xEE_F3FA, 0xE2_EAF6, 0xFF_FFFF], 0x2F_6FEB, 0x2F_6FEB),
        light("Mint", [0xED_F6F2, 0xE0_EFE8, 0xFF_FFFF], 0x0F_9D77, 0x0F_9D77),
        light("Blush", [0xFB_F0F3, 0xF4_E2E8, 0xFF_FFFF], 0xD9_466F, 0xD9_466F),
        light("Sand", [0xF7_F1E7, 0xEE_E5D6, 0xFF_FDF8], 0xC4_6A12, 0xD9_822B),
    ]
}

/// The one with that name, or the first for a name that's unknown.
pub fn find(name: &str, cover: u32) -> Palette {
    let all = all(cover);
    all.into_iter().find(|p| p.name == name).unwrap_or(all[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_names_get_the_first_and_only_album_follows_the_song() {
        assert_eq!(find("Neon", 0).name, "Graphite");
        let (red, blue) = (all(0xFFDC_1E28), all(0xFF1E_3CDC));
        let differ: Vec<_> = red.iter().zip(&blue).filter(|(a, b)| a != b).map(|(a, _)| a.name).collect();
        assert_eq!(differ, [ALBUM]);
        assert!(red[..DARK].iter().all(|p| !p.light) && red[DARK..].iter().all(|p| p.light));
    }
}
