#![no_main]
use brightkiln::{Color, Rect, Surface};
use libfuzzer_sys::fuzz_target;

fn i(d: &mut &[u8]) -> i32 {
    let (head, rest) = d.split_at(d.len().min(4));
    *d = rest;
    let mut b = [0u8; 4];
    b[..head.len()].copy_from_slice(head);
    i32::from_le_bytes(b)
}

// Interpret the input as a stream of drawing commands with arbitrary i32 operands.
fuzz_target!(|data: &[u8]| {
    let mut d = data;
    let mut s = Surface::new(37, 23);
    let mut other = Surface::new(5, 5);
    other.fill(Color::new(1, 2, 3, 200));
    while let Some((&op, rest)) = d.split_first() {
        d = rest;
        let c = Color::from_u32(i(&mut d) as u32);
        match op % 9 {
            0 => s.rect(Rect { x: i(&mut d), y: i(&mut d), w: i(&mut d), h: i(&mut d) }, c),
            1 => s.rect_outline(Rect { x: i(&mut d), y: i(&mut d), w: i(&mut d), h: i(&mut d) }, i(&mut d), c),
            2 => s.line(i(&mut d), i(&mut d), i(&mut d), i(&mut d), c),
            3 => s.line_thick(i(&mut d), i(&mut d), i(&mut d), i(&mut d), f32::from_bits(i(&mut d) as u32), c),
            4 => s.circle(i(&mut d), i(&mut d), i(&mut d), c),
            5 => s.circle_outline(i(&mut d), i(&mut d), i(&mut d), c),
            6 => s.polygon(&[(i(&mut d), i(&mut d)), (i(&mut d), i(&mut d)), (i(&mut d), i(&mut d))], c),
            7 => s.blit(&other, i(&mut d), i(&mut d)),
            _ => s.set(i(&mut d), i(&mut d), c),
        }
    }
    assert_eq!(s.as_bytes().len(), 37 * 23 * 4);
});
