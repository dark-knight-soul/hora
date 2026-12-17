// Подложка «матовое стекло» под текстом и сборка готового слоя: (подложка) + кадр с текстом.
use super::compose::Frame;
use super::raster::{box_blur, luma};
use windows_sys::Win32::Foundation::RECT;

/// Чтение куска фона (обоев): (x, y, ширина, высота, куда положить точки 0x00RRGGBB) → удалось ли.
pub type BgReader<'a> = dyn Fn(i32, i32, i32, i32, &mut [u32]) -> bool + 'a;

/// Подложка под текстом: размытая копия обоев, затемнённая (или осветлённая), со скруглёнными краями.
pub struct Plate {
    pub dark: bool,  // true — тёмное стекло (под светлым текстом), false — светлое
    pub pad: i32,    // отступ от текста до края подложки
    pub radius: i32, // скругление углов
    pub blur: i32,   // сила размытия обоев под подложкой
    pub alpha: u32,  // непрозрачность 0..255
}

impl Plate {
    /// Размеры подложки — от высоты монитора (или картинки предпросмотра).
    pub fn for_height(h: i32, dark: bool, opacity_pct: u32) -> Plate {
        Plate {
            dark,
            pad: (h as f32 * 0.03) as i32,
            radius: (h as f32 * 0.028) as i32,
            blur: ((h as f32 * 0.012) as i32).max(3),
            alpha: opacity_pct.clamp(10, 100) * 255 / 100,
        }
    }
}

/// Доли светлых и тёмных точек в куске картинки (по каждой 4-й точке).
pub fn split_of(px: &[u32]) -> (f32, f32) {
    let (mut light, mut dark, mut n) = (0u32, 0u32, 0u32);
    for p in px.iter().step_by(4) {
        let l = luma(*p & 0xFF_FFFF);
        if l > 165 {
            light += 1;
        } else if l < 90 {
            dark += 1;
        }
        n += 1;
    }
    if n == 0 {
        (0.0, 0.0)
    } else {
        (light as f32 / n as f32, dark as f32 / n as f32)
    }
}

/// Размытые обои под подложкой. Считаются с запасом вокруг, поэтому, пока обои те же,
/// а часы не уехали за запас (ширина текста чуть меняется каждую секунду), размытие не пересчитывается.
pub struct BlurCache {
    id: u64,      // какие обои (время изменения и размер файла фона)
    blur: i32,    // сила размытия
    inner: RECT,  // где размытие точное
    area: RECT,   // что лежит в px: inner плюс краевой запас для размытия
    px: Vec<u32>, // размытые обои, 0x00RRGGBB
}

impl Default for BlurCache {
    fn default() -> Self {
        let z = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        BlurCache {
            id: 0,
            blur: 0,
            inner: z,
            area: z,
            px: Vec::new(),
        }
    }
}

fn contains(a: &RECT, b: &RECT) -> bool {
    a.left <= b.left && a.top <= b.top && a.right >= b.right && a.bottom >= b.bottom
}

/// Размыть обои в прямоугольнике inner. Читаем с запасом 3·blur вокруг: три прохода размытия
/// «дотягиваются» до 3·blur, и у краёв берутся настоящие обои, а не чернота (без тёмной каймы).
fn blur_area(read_bg: &BgReader<'_>, inner: RECT, blur: i32, id: u64) -> BlurCache {
    let m = blur * 3;
    let area = RECT {
        left: inner.left - m,
        top: inner.top - m,
        right: inner.right + m,
        bottom: inner.bottom + m,
    };
    let (bw, bh) = (area.right - area.left, area.bottom - area.top);
    let mut px = vec![0u32; (bw * bh).max(0) as usize];
    if !read_bg(area.left, area.top, bw, bh, &mut px) {
        px.fill(0x0030_3036);
    }
    let mut ch: [Vec<u8>; 3] = [vec![0; px.len()], vec![0; px.len()], vec![0; px.len()]];
    for (i, v) in px.iter().enumerate() {
        ch[0][i] = ((v >> 16) & 0xFF) as u8;
        ch[1][i] = ((v >> 8) & 0xFF) as u8;
        ch[2][i] = (v & 0xFF) as u8;
    }
    for c in ch.iter_mut() {
        for _ in 0..3 {
            box_blur(c, bw, bh, blur);
        }
    }
    for (i, v) in px.iter_mut().enumerate() {
        *v = ((ch[0][i] as u32) << 16) | ((ch[1][i] as u32) << 8) | ch[2][i] as u32;
    }
    BlurCache { id, blur, inner, area, px }
}

/// Готовый слой: (подложка, если нужна) + кадр с текстом. Координаты — те же, в которых дан (x, y)
/// и в которых читает фон read_bg(x, y, w, h, out). Возвращает пиксели (премультиплицированные) и прямоугольник.
/// cache — (кэш размытия, «какие обои»): если дан, размытие берётся из него и обновляется только при нужде.
pub fn make_layer(
    fr: &Frame,
    x: i32,
    y: i32,
    plate: Option<&Plate>,
    read_bg: &BgReader<'_>,
    cache: Option<(&mut BlurCache, u64)>,
) -> (Vec<u32>, RECT) {
    let (aw, ah) = (fr.all.right - fr.all.left, fr.all.bottom - fr.all.top);
    let frame = RECT {
        left: x,
        top: y,
        right: x + aw,
        bottom: y + ah,
    };
    let (tw, th) = (fr.text.right - fr.text.left, fr.text.bottom - fr.text.top);
    let tx = x + (fr.text.left - fr.all.left);
    let ty = y + (fr.text.top - fr.all.top);
    let pr = plate.map(|p| RECT {
        left: tx - p.pad,
        top: ty - p.pad,
        right: tx + tw + p.pad,
        bottom: ty + th + p.pad,
    });
    let u = match pr {
        Some(r) => RECT {
            left: frame.left.min(r.left),
            top: frame.top.min(r.top),
            right: frame.right.max(r.right),
            bottom: frame.bottom.max(r.bottom),
        },
        None => frame,
    };
    let (uw, uh) = (u.right - u.left, u.bottom - u.top);
    let mut out = vec![0u32; (uw * uh).max(0) as usize];

    // 1) подложка: размытые обои + оттенок, края скруглены со сглаживанием
    if let (Some(p), Some(r)) = (plate, pr) {
        let fresh;
        let bc: &BlurCache = match cache {
            Some((c, id)) => {
                if c.id != id || c.blur != p.blur || c.px.is_empty() || !contains(&c.inner, &r) {
                    // промах: размываем с запасом в отступ подложки со всех сторон
                    let s = p.pad.max(8);
                    *c = blur_area(
                        read_bg,
                        RECT {
                            left: r.left - s,
                            top: r.top - s,
                            right: r.right + s,
                            bottom: r.bottom + s,
                        },
                        p.blur,
                        id,
                    );
                }
                c
            }
            None => {
                fresh = blur_area(read_bg, r, p.blur, 0);
                &fresh
            }
        };
        draw_plate(&mut out, u, p, r, bc);
    }

    // 2) поверх — кадр с текстом (тоже премультиплицированный)
    let src = fr.pixels();
    for row in 0..ah {
        for col in 0..aw {
            let s = src[((fr.all.top + row) * fr.w + fr.all.left + col) as usize];
            let sa = s >> 24;
            if sa == 0 {
                continue;
            }
            let o = ((frame.top - u.top + row) * uw + (frame.left - u.left + col)) as usize;
            let d = out[o];
            let mix = |sh: u32| -> u32 { (((s >> sh) & 0xFF) + ((d >> sh) & 0xFF) * (255 - sa) / 255).min(255) };
            out[o] = (mix(24) << 24) | (mix(16) << 16) | (mix(8) << 8) | mix(0);
        }
    }
    (out, u)
}

/// Рисует подложку в слой `out` (он занимает прямоугольник `u`): размытые обои из `bc` + оттенок,
/// края скруглены со сглаживанием. `r` — место подложки в тех же координатах.
fn draw_plate(out: &mut [u32], u: RECT, p: &Plate, r: RECT, bc: &BlurCache) {
    let uw = u.right - u.left;
    let (pw, ph) = (r.right - r.left, r.bottom - r.top);
    let bw = bc.area.right - bc.area.left;
    let (ox, oy) = (r.left - bc.area.left, r.top - bc.area.top);
    let rad = p.radius.min(pw / 2).min(ph / 2) as f32;
    let (hw, hh) = (pw as f32 / 2.0, ph as f32 / 2.0);
    for yy in 0..ph {
        for xx in 0..pw {
            // покрытие скруглённого прямоугольника (0..1) — для мягких краёв
            let qx = ((xx as f32 + 0.5 - hw).abs() - (hw - rad)).max(0.0);
            let qy = ((yy as f32 + 0.5 - hh).abs() - (hh - rad)).max(0.0);
            let cov = (0.5 - ((qx * qx + qy * qy).sqrt() - rad)).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let v = bc.px[((yy + oy) * bw + xx + ox) as usize];
            let tint = |v: u32| -> u32 {
                let v = (v & 0xFF) as f32;
                (if p.dark { v * 0.56 } else { v * 0.58 + 105.0 }).clamp(0.0, 255.0) as u32
            };
            // прозрачность подложки — из настроек (сквозь неё видны чёткие обои)
            let a = (cov * p.alpha as f32) as u32;
            let (rr, gg, bb) = (tint(v >> 16) * a / 255, tint(v >> 8) * a / 255, tint(v) * a / 255);
            let o = ((r.top - u.top + yy) * uw + (r.left - u.left + xx)) as usize;
            out[o] = (a << 24) | (rr << 16) | (gg << 8) | bb;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::compose::test_frame;
    use super::super::raster::fnv;
    use super::*;

    const TEXT: RECT = RECT {
        left: 12,
        top: 10,
        right: 52,
        bottom: 30,
    };
    const ALL: RECT = RECT {
        left: 6,
        top: 5,
        right: 60,
        bottom: 38,
    };

    /// Кадр-образец 64×40: узор «текста» внутри TEXT и «тень» вокруг него внутри ALL.
    fn frame() -> Frame {
        test_frame(64, 40, TEXT, ALL, |x, y| {
            let inside = (12..52).contains(&x) && (10..30).contains(&y);
            let in_all = (6..60).contains(&x) && (5..38).contains(&y);
            let a = if inside {
                ((x * 7 + y * 13) % 256) as u32
            } else if in_all {
                ((x + y) % 90) as u32
            } else {
                0
            };
            let c = if inside { a * 200 / 255 } else { 0 };
            (a << 24) | (c << 16) | ((c / 2) << 8) | (c / 3)
        })
    }

    /// «Обои» 400×300 с узором; за их краями — чернота.
    fn bg(x: i32, y: i32, w: i32, h: i32, out: &mut [u32]) -> bool {
        for yy in 0..h {
            for xx in 0..w {
                let (gx, gy) = (x + xx, y + yy);
                let outside = gx < 0 || gy < 0 || gx >= 400 || gy >= 300;
                let v = (((gx * 5) & 0xFF) as u32) << 16 | (((gy * 3) & 0xFF) as u32) << 8 | (((gx ^ gy) & 0xFF) as u32);
                out[(yy * w + xx) as usize] = if outside { 0 } else { v };
            }
        }
        true
    }

    fn no_bg(_: i32, _: i32, _: i32, _: i32, _: &mut [u32]) -> bool {
        false
    }

    fn rc(r: RECT) -> (i32, i32, i32, i32) {
        (r.left, r.top, r.right, r.bottom)
    }

    #[test]
    fn plate_sizes_from_height() {
        let p = Plate::for_height(300, true, 80);
        assert_eq!((p.dark, p.pad, p.radius, p.blur, p.alpha), (true, 9, 8, 3, 204));
        let p = Plate::for_height(1080, false, 35);
        assert_eq!((p.dark, p.pad, p.radius, p.blur, p.alpha), (false, 32, 30, 12, 89));
        // непрозрачность — от 10 до 100 процентов, размытие — не меньше 3
        assert_eq!(Plate::for_height(100, true, 0).alpha, 25);
        assert_eq!(Plate::for_height(100, true, 500).alpha, 255);
        assert_eq!(Plate::for_height(100, true, 50).blur, 3);
    }

    #[test]
    fn light_and_dark_shares() {
        assert_eq!(split_of(&[]), (0.0, 0.0));
        assert_eq!(split_of(&[0xFFFFFF; 64]), (1.0, 0.0));
        assert_eq!(split_of(&[0x000000; 64]), (0.0, 1.0));
        // серое (ни светлое, ни тёмное) не считается никуда
        assert_eq!(split_of(&[0x808080; 64]), (0.0, 0.0));
        // смотрится каждая четвёртая точка: 0, 4, 8, 12
        let mut px = [0x808080u32; 16];
        px[0] = 0xFFFFFF;
        px[4] = 0x101010;
        px[5] = 0xFFFFFF; // эта точка в выборку не попадает
        assert_eq!(split_of(&px), (0.25, 0.25));
        // верхний байт (прозрачность) на яркость не влияет
        assert_eq!(split_of(&[0xFF00_0000; 8]), (0.0, 1.0));
        let mut pat = vec![0u32; 4000];
        bg(0, 0, 100, 40, &mut pat);
        assert_eq!(split_of(&pat), (0.0, 0.671));
    }

    #[test]
    fn rect_contains() {
        let big = RECT {
            left: 0,
            top: 0,
            right: 10,
            bottom: 10,
        };
        assert!(contains(&big, &big));
        assert!(contains(
            &big,
            &RECT {
                left: 2,
                top: 3,
                right: 9,
                bottom: 10
            }
        ));
        assert!(!contains(
            &big,
            &RECT {
                left: -1,
                top: 3,
                right: 9,
                bottom: 10
            }
        ));
        assert!(!contains(
            &big,
            &RECT {
                left: 2,
                top: 3,
                right: 9,
                bottom: 11
            }
        ));
    }

    // без подложки слой — это просто вырезанный кадр (то, что лежит в прямоугольнике all)
    #[test]
    fn layer_without_plate_is_the_frame() {
        let fr = frame();
        let (px, r) = make_layer(&fr, 100, 80, None, &bg, None);
        assert_eq!(rc(r), (100, 80, 154, 113));
        assert_eq!(px.len(), 54 * 33);
        let src = fr.pixels();
        for row in 0..33 {
            for col in 0..54 {
                assert_eq!(
                    px[(row * 54 + col) as usize],
                    src[((5 + row) * 64 + 6 + col) as usize],
                    "точка ({col}, {row})"
                );
            }
        }
        assert_eq!(fnv(&px), 0xbd78_2d51_bdf3_1c0f);
    }

    // подложка шире текста на отступ со всех сторон; цвет везде умножен на прозрачность
    #[test]
    fn layer_with_plate() {
        let fr = frame();
        let dark = Plate::for_height(300, true, 80);
        let (px, r) = make_layer(&fr, 100, 80, Some(&dark), &bg, None);
        // текст стоит в (106, 85)–(146, 105); подложка — на 9 шире: (97, 76)–(155, 114)
        assert_eq!(rc(r), (97, 76, 155, 114));
        assert_eq!(px.len(), 58 * 38);
        for p in &px {
            let a = p >> 24;
            assert!(((p >> 16) & 0xFF) <= a && ((p >> 8) & 0xFF) <= a && (p & 0xFF) <= a, "{p:08X}");
        }
        // углы скруглены — в самом углу пусто, а в середине подложка не прозрачнее настройки (80% = 204)
        assert_eq!(px[0], 0);
        assert_eq!(px[px.len() - 1], 0);
        assert!(px[(19 * 58 + 2) as usize] >> 24 >= 204);
        assert_eq!(fnv(&px), 0x98f0_1aa2_1da3_e105);
        let light = Plate::for_height(300, false, 35);
        let (px, r) = make_layer(&fr, 100, 80, Some(&light), &bg, None);
        assert_eq!(rc(r), (97, 76, 155, 114));
        assert_eq!(fnv(&px), 0xf023_5e96_3dec_e6b7);
    }

    // светлое стекло светлее тёмного при тех же обоях
    #[test]
    fn dark_plate_is_darker() {
        let fr = test_frame(64, 40, TEXT, ALL, |_, _| 0);
        let gray = |_: i32, _: i32, _: i32, _: i32, out: &mut [u32]| {
            out.fill(0x808080);
            true
        };
        let at = |dark: bool| make_layer(&fr, 100, 80, Some(&Plate::for_height(300, dark, 100)), &gray, None).0[(19 * 58 + 29) as usize];
        // серое 128: тёмное стекло — 128·0,56 = 71, светлое — 128·0,58 + 105 = 179; непрозрачность полная
        assert_eq!(at(true), 0xFF47_4747);
        assert_eq!(at(false), 0xFFB3_B3B3);
    }

    // обои не прочитались — подложка всё равно рисуется, из запасного тёмно-серого
    #[test]
    fn plate_without_wallpaper() {
        let fr = frame();
        let dark = Plate::for_height(300, true, 80);
        let (px, r) = make_layer(&fr, 100, 80, Some(&dark), &no_bg, None);
        assert_eq!(rc(r), (97, 76, 155, 114));
        assert_eq!(fnv(&px), 0x82de_2891_c26c_71c3);
    }

    #[test]
    fn blur_reads_with_margin() {
        let calls = std::cell::RefCell::new(Vec::new());
        let reader = |x: i32, y: i32, w: i32, h: i32, out: &mut [u32]| {
            calls.borrow_mut().push((x, y, w, h));
            bg(x, y, w, h, out)
        };
        let b = blur_area(
            &reader,
            RECT {
                left: 10,
                top: 10,
                right: 40,
                bottom: 30,
            },
            3,
            5,
        );
        // запас — три силы размытия с каждой стороны
        assert_eq!(rc(b.area), (1, 1, 49, 39));
        assert_eq!(rc(b.inner), (10, 10, 40, 30));
        assert_eq!((b.id, b.blur, b.px.len()), (5, 3, 48 * 38));
        assert_eq!(*calls.borrow(), [(1, 1, 48, 38)]);
        assert_eq!(fnv(&b.px), 0x7f87_ae42_10e9_a675);
        // ровный фон после размытия остаётся ровным вдали от краёв
        let flat = |_: i32, _: i32, _: i32, _: i32, out: &mut [u32]| {
            out.fill(0x406080);
            true
        };
        let b = blur_area(
            &flat,
            RECT {
                left: 10,
                top: 10,
                right: 40,
                bottom: 30,
            },
            3,
            0,
        );
        assert_eq!(b.px[(19 * 48 + 24) as usize], 0x406080);
    }

    // кэш размытия: пока обои те же и подложка не вышла за запас, обои заново не читаются
    #[test]
    fn blur_cache_reused() {
        let fr = frame();
        let dark = Plate::for_height(300, true, 80);
        let reads = std::cell::Cell::new(0);
        let reader = |x: i32, y: i32, w: i32, h: i32, out: &mut [u32]| {
            reads.set(reads.get() + 1);
            bg(x, y, w, h, out)
        };
        let mut cache = BlurCache::default();
        let (px, r) = make_layer(&fr, 100, 80, Some(&dark), &reader, Some((&mut cache, 7)));
        // картинка с кэшем — та же, что и без него
        assert_eq!((fnv(&px), rc(r)), (0x98f0_1aa2_1da3_e105, (97, 76, 155, 114)));
        assert_eq!(
            (rc(cache.inner), rc(cache.area), cache.px.len()),
            ((88, 67, 164, 123), (79, 58, 173, 132), 6956)
        );
        assert_eq!(reads.get(), 1);
        // часы чуть сдвинулись — подложка ещё внутри запаса, читать обои не нужно
        let (px, _) = make_layer(&fr, 103, 82, Some(&dark), &reader, Some((&mut cache, 7)));
        assert_eq!(
            (fnv(&px), reads.get(), rc(cache.inner)),
            (0xa6f6_74c7_18f0_3f14, 1, (88, 67, 164, 123))
        );
        // и результат из кэша совпадает с расчётом без кэша
        assert_eq!(fnv(&make_layer(&fr, 103, 82, Some(&dark), &bg, None).0), 0xa6f6_74c7_18f0_3f14);
        // уехали далеко — кэш пересчитывается под новое место
        let (px, _) = make_layer(&fr, 300, 200, Some(&dark), &reader, Some((&mut cache, 7)));
        assert_eq!(
            (fnv(&px), reads.get(), rc(cache.inner)),
            (0x48f4_36c6_00a3_0add, 2, (288, 187, 364, 243))
        );
    }

    #[test]
    fn blur_cache_dropped_on_change() {
        let fr = frame();
        let dark = Plate::for_height(300, true, 80);
        let reads = std::cell::Cell::new(0);
        let reader = |x: i32, y: i32, w: i32, h: i32, out: &mut [u32]| {
            reads.set(reads.get() + 1);
            bg(x, y, w, h, out)
        };
        let mut cache = BlurCache::default();
        make_layer(&fr, 100, 80, Some(&dark), &reader, Some((&mut cache, 7)));
        // сменились обои (другая метка) — читаем заново
        make_layer(&fr, 100, 80, Some(&dark), &reader, Some((&mut cache, 8)));
        assert_eq!((reads.get(), cache.id), (2, 8));
        // сменилась сила размытия — тоже
        let stronger = Plate {
            blur: 5,
            ..Plate::for_height(300, true, 80)
        };
        make_layer(&fr, 100, 80, Some(&stronger), &reader, Some((&mut cache, 8)));
        assert_eq!((reads.get(), cache.blur), (3, 5));
        // без подложки кэш не трогается и обои не читаются
        make_layer(&fr, 100, 80, None, &reader, Some((&mut cache, 9)));
        assert_eq!((reads.get(), cache.id), (3, 8));
    }
}
