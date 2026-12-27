
//! The per-pixel and per-frame work of a software-rendered UI, with the algorithms of Xen's raster.
use std::time::Instant;
const W: usize = 980;
const H: usize = 720;
const PAIR: u32 = 0x00ff_00ff;
const HALVES: u32 = 0x007f_007f;

#[inline]
fn over_255(p: u32) -> u32 { ((p + 0x0001_0001 + ((p >> 8) & PAIR)) >> 8) & PAIR }
#[inline]
fn mix(d: u32, s: u32, a: u32) -> u32 {
    let rest = 255 - a;
    let rb = over_255((s & PAIR) * a + (d & PAIR) * rest + HALVES);
    let g = over_255(((s >> 8) & 255) * a + ((d >> 8) & 255) * rest + HALVES);
    rb | (g << 8)
}
#[inline]
fn blend(d: u32, s: u32, a: u32) -> u32 { if a == 0 { d } else if a == 255 { s } else { mix(d, s, a) } }
#[inline]
fn rounded(v: f32) -> u32 { let w = v as i32; let t = if v - w as f32 >= 0.5 { w + 1 } else { w }; t as u32 }

#[derive(Clone, Copy, PartialEq)]
struct Item { left: u32, top: u32, right: u32, bottom: u32, color: u32, radius: f32, offset: u32, stride: u32 }

fn compose(items: &mut Vec<Item>, glyphs: usize, frame: usize) -> usize {
    let mut used = 0; let mut changed = 0;
    let mut put = |one: Item| {
        if used < items.len() { if items[used] != one { items[used] = one; changed += 1; } } else { items.push(one); changed += 1; }
        used += 1;
    };
    for i in 0..100usize {
        let x = (10 + 96 * (i % 10)) as u32; let y = (10 + 70 * (i / 10)) as u32;
        let color = if i == frame % 100 { 0x008844 } else { 0x343434 };
        put(Item { left: x, top: y, right: x + 90, bottom: y + 64, color, radius: 9.0, offset: 0, stride: 0 });
        for g in 0..10usize {
            let gx = x + 6 + g as u32 * 8; let gy = y + 24;
            put(Item { left: gx, top: gy, right: gx + 8, bottom: gy + 11, color: 0xffffff, radius: 0.0, offset: ((i + g) % glyphs * 88) as u32, stride: 8 });
        }
    }
    changed
}

fn paint(items: &[Item], atlas: &[u8], pixels: &mut [u32]) {
    pixels.fill(0x121212);
    for it in items {
        let (l, r) = (it.left as usize, it.right as usize);
        if it.stride != 0 {
            let mut src = it.offset as usize;
            for y in it.top as usize..it.bottom as usize {
                let row = &mut pixels[y * W + l..y * W + r];
                let mask = &atlas[src..src + row.len()];
                for i in 0..row.len() { row[i] = blend(row[i], it.color, mask[i] as u32); }
                src += it.stride as usize;
            }
        } else {
            let rad = it.radius; let x0 = l as f32; let x1 = r as f32; let y0 = it.top as f32; let y1 = it.bottom as f32;
            for y in it.top as usize..it.bottom as usize {
                let row = &mut pixels[y * W + l..y * W + r];
                let cy = y as f32 + 0.5;
                let dy = (y0 + rad - cy).max(cy - (y1 - rad));
                if dy <= 0.0 { row.fill(it.color); continue; }
                let n = rad as usize;
                let m = row.len();
                row[n..m - n].fill(it.color);
                for k in 0..2 * n {
                    let i = if k < n { k } else { m - 2 * n + k };
                    let x = (l + i) as f32 + 0.5;
                    let dx = (x0 + rad - x).max(x - (x1 - rad)).max(0.0);
                    let c = (rad + 0.5 - (dx * dx + dy * dy).sqrt()).max(0.0).min(1.0);
                    row[i] = blend(row[i], it.color, rounded(c * 255.0));
                }
            }
        }
    }
}

fn shadow(pixels: &mut [u32]) {
    let (l, t, r, b, rad, blur) = (90.0f32, 102.0f32, 890.0f32, 582.0f32, 54.0f32, 36.0f32);
    for row in 60..630usize {
        let y = row as f32 + 0.5;
        let down = (t - y).max(y - b) + rad;
        let line = &mut pixels[row * W + 50..row * W + 930];
        for i in 0..line.len() {
            let x = (50 + i) as u32 as f32 + 0.5;
            let dx = (l - x).max(x - r) + rad;
            let corner = (dx * dx + down * down).sqrt();
            let side = dx.max(down);
            let d = if dx <= 0.0 || down <= 0.0 { side } else { corner } - rad;
            let p = (0.5 - d / (2.0 * blur)).max(0.0).min(1.0);
            let a = p * p * (3.0 - 2.0 * p);
            line[i] = blend(line[i], 0x357df7, rounded(165.0 * a));
        }
    }
}

fn blur(src: &[u32], out: &mut [u32], kernel: &[u32]) {
    let n = kernel.len();
    for y in 0..H {
        let from = &src[y * W..(y + 1) * W];
        let to = &mut out[y * W..(y + 1) * W];
        for x in 0..W - n {
            let window = &from[x..x + n];
            let mut rb = 0u64; let mut g = 0u64;
            for k in 0..n {
                let p = window[k]; let w = kernel[k] as u64;
                rb += (((p & 0xff) as u64) | (((p >> 16) & 0xff) as u64) << 32) * w;
                g += ((p >> 8) & 0xff) as u64 * w;
            }
            let lo = ((rb & 0xffff_ffff) + 32768 >> 16) as u32; let hi = ((rb >> 32) + 32768 >> 16) as u32; let mid = (g + 32768 >> 16) as u32;
            to[x] = lo | mid << 8 | hi << 16;
        }
    }
}

fn hash(pixels: &[u32]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &p in pixels { h = (h ^ p as u64).wrapping_mul(0x100_0000_01b3); }
    h
}

fn main() {
    let mut atlas = Vec::with_capacity(11 * 88);
    let mut s = 0x9e37_79b9u32;
    for _ in 0..11 * 88 {
        s ^= s << 13; s ^= s >> 17; s ^= s << 5;
        let k = s % 10;
        atlas.push(if k < 5 { 0u8 } else if k < 8 { 255 } else { (s >> 8 & 255) as u8 });
    }
    let mut pixels = vec![0u32; W * H];
    let mut out = vec![0u32; W * H];
    let mut items: Vec<Item> = Vec::new();
    let kernel: Vec<u32> = (0..25u32).map(|i| { let d = if i < 12 { i } else { 24 - i }; 387 * (d + 1) + if i == 12 { 131 } else { 0 } }).collect();
    let mut t = [u128::MAX; 4]; let mut sum = 0u64;
    for frame in 0..200usize {
        let a = Instant::now();
        sum = sum.wrapping_add(compose(&mut items, 11, frame) as u64);
        let b = Instant::now();
        paint(&items, &atlas, &mut pixels);
        let c = Instant::now();
        shadow(&mut pixels);
        let d = Instant::now();
        if frame % 10 == 0 { blur(&pixels, &mut out, &kernel); }
        let e = Instant::now();
        t[0] = t[0].min((b - a).as_nanos()); t[1] = t[1].min((c - b).as_nanos()); t[2] = t[2].min((d - c).as_nanos()); if frame % 10 == 0 { t[3] = t[3].min((e - d).as_nanos()); }
        if frame % 50 == 0 { sum = sum.wrapping_mul(31).wrapping_add(hash(&pixels)).wrapping_mul(31).wrapping_add(hash(&out)); }
    }
    println!("best ns: compose {} paint {} shadow {} blur {} sum {sum}", t[0], t[1], t[2], t[3]);
}
