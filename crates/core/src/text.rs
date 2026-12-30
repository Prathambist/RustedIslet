/// Paints `argb` over a pixel by how much of it a letter covers, from 0 to 255. Pixels outside the
/// island are clear and stay so, which keeps letters inside its shape. On a see-through island they
/// are as solid as elsewhere. Pixels are alpha, red,
/// green, blue, already multiplied by alpha.
pub fn paint(pixel: &mut u32, argb: u32, coverage: u8) {
    let part = |argb: u32, shift: u32| argb >> shift & 0xFF;
    let under = part(*pixel, 24);
    let over = part(argb, 24) * u32::from(coverage) / 255;
    if under == 0 {
        return;
    }
    let mix = |new: u32, shift: u32| ((new * over + part(*pixel, shift) * (255 - over) + 127) / 255) << shift;
    *pixel = mix(255, 24) | mix(part(argb, 16), 16) | mix(part(argb, 8), 8) | mix(part(argb, 0), 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_blend_with_the_island_and_never_leave_it() {
        let painted = |mut pixel: u32, argb: u32, coverage: u8| {
            paint(&mut pixel, argb, coverage);
            pixel
        };
        assert_eq!(painted(0xFF00_0000, 0xFFFF_8040, 255), 0xFFFF_8040);
        assert_eq!(painted(0xFF10_2030, 0xFFFF_FFFF, 0), 0xFF10_2030);
        assert_eq!(painted(0xFF00_0000, 0x80FF_FFFF, 255), 0xFF80_8080);
        assert_eq!(painted(0, 0xFFFF_FFFF, 255), 0);
        // On a see-through island a letter is solid, and a soft one adds to what's there.
        assert_eq!(painted(0x8000_0000, 0xFFFF_FFFF, 255), 0xFFFF_FFFF);
        assert_eq!(painted(0x8000_0000, 0x80FF_FFFF, 255), 0xC080_8080);
    }
}
