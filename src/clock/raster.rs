// Работа с точками в памяти: сглаживание маски, цвет, тень, обводка, свечение, размытие.
// Чистые функции над срезами — без окон и GDI.
use windows_sys::Win32::Foundation::RECT;

/// Уменьшает чёрно-белую маску (1 бит на точку, строки по `stride` байт) в 4 раза по каждой стороне:
/// в каждом квадрате 4×4 считаем закрашенные точки → прозрачность 0..255 (17 уровней сглаживания).
/// `cw`, `ch` — размер результата; маска должна быть не меньше 4·cw × 4·ch точек.
pub(super) fn downsample(mask: &[u8], stride: usize, cw: usize, ch: usize) -> Vec<u8> {
    let mut alpha = vec![0u8; cw * ch];
    for y in 0..ch {
        let rows = [
            &mask[(y * 4) * stride..],
            &mask[(y * 4 + 1) * stride..],
            &mask[(y * 4 + 2) * stride..],
            &mask[(y * 4 + 3) * stride..],
        ];
        for x in 0..cw {
            let shift = if x % 2 == 0 { 4 } else { 0 }; // в байте 8 точек: старший полубайт — левые четыре
            let mut cnt = 0u32;
            for r in &rows {
                cnt += ((r[x / 2] >> shift) & 0x0F).count_ones();
            }
            alpha[y * cw + x] = (cnt * 255 / 16) as u8;
        }
    }
    alpha
}

/// Добавляет к буквам тень: копия букв, сдвинутая на `off` вниз-вправо и размытая на `blur`.
/// `glow` — плотный ореол (как у субтитров) вместо мягкой тени. В `alpha` остаётся «буквы + тень»;
/// возвращает прозрачность одних букв (по ней потом выбирается цвет) и рамку тени.
pub(super) fn add_shadow(alpha: &mut [u8], cw: i32, ch: i32, off: i32, blur: i32, glow: bool) -> (Vec<u8>, Option<RECT>) {
    let n = alpha.len();
    let mut sh = vec![0u8; n];
    for y in 0..(ch - off) {
        let src = (y * cw) as usize;
        let dst = ((y + off) * cw + off) as usize;
        sh[dst..dst + (cw - off) as usize].copy_from_slice(&alpha[src..src + (cw - off) as usize]);
    }
    if blur > 0 {
        for _ in 0..3 {
            box_blur(&mut sh, cw, ch, blur);
        }
    }
    let shadow_box = bbox(&sh, cw, ch);
    for i in 0..n {
        let a = alpha[i] as u32;
        let sv = if glow {
            (sh[i] as u32 * 3).min(255)
        } else {
            sh[i] as u32 * 150 / 255
        };
        let s = sv * (255 - a) / 255;
        alpha[i] = (a + s).min(255) as u8;
        sh[i] = a as u8; // запоминаем «чистый» текст для цвета
    }
    (sh, shadow_box)
}

/// Яркость цвета 0xRRGGBB по шкале 0..255 (как её видит глаз).
pub(super) fn luma(c: u32) -> u32 {
    (((c >> 16) & 0xFF) * 299 + ((c >> 8) & 0xFF) * 587 + (c & 0xFF) * 114) / 1000
}

/// Пишет премультиплицированные BGRA-пиксели: цвет текста там, где текст; тень — где тень.
/// Под светлым текстом тень чёрная, под тёмным — светлая (иначе тёмный текст не читается).
pub(super) fn write_pixels(px: &mut [u32], alpha: &[u8], text_a: Option<&[u8]>, color: u32) {
    let (r, g, b) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
    let shadow: u32 = if luma(color) < 110 { 235 } else { 0 };
    for i in 0..px.len() {
        let oa = alpha[i] as u32;
        let ta = match text_a {
            Some(t) => t[i] as u32,
            None => oa,
        };
        let sa = oa - ta.min(oa);
        let s = shadow * sa / 255;
        px[i] = (oa << 24) | ((r * ta / 255 + s) << 16) | ((g * ta / 255 + s) << 8) | (b * ta / 255 + s);
    }
}

/// Оставляет от залитых букв в прямоугольнике только обводку толщиной ~k пикселей.
pub(super) fn outline_region(a: &mut [u8], cw: i32, r: RECT, k: i32) {
    // пустой или «вывернутый» прямоугольник (строка целиком за краем холста) — обводить нечего
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
    let k = k as usize;
    let mut src = vec![0u8; w * h];
    for y in 0..h {
        let s = (r.top as usize + y) * cw as usize + r.left as usize;
        src[y * w..(y + 1) * w].copy_from_slice(&a[s..s + w]);
    }
    // «сжатие» = минимум по квадрату (2k+1)×(2k+1): сначала по строкам, потом по столбцам
    let mut tmp = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            tmp[y * w + x] = if x < k || x + k >= w {
                0
            } else {
                *src[y * w + x - k..=y * w + x + k].iter().min().unwrap()
            };
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut mn = 255u8;
            if y < k || y + k >= h {
                mn = 0;
            } else {
                for yy in y - k..=y + k {
                    mn = mn.min(tmp[yy * w + x]);
                }
            }
            let i = (r.top as usize + y) * cw as usize + r.left as usize + x;
            a[i] = src[y * w + x].saturating_sub(mn);
        }
    }
}

/// Рамка вокруг всех заметных точек (прозрачность больше 6); None — картинка пустая.
pub(super) fn bbox(a: &[u8], w: i32, h: i32) -> Option<RECT> {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
    for y in 0..h {
        let row = &a[(y * w) as usize..((y + 1) * w) as usize];
        for (x, &v) in row.iter().enumerate() {
            if v > 6 {
                let x = x as i32;
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    if x1 < 0 {
        None
    } else {
        Some(RECT {
            left: x0,
            top: y0,
            right: x1 + 1,
            bottom: y1 + 1,
        })
    }
}

/// Свечение «светодиодов»: размытая копия букв того же цвета, мягко вокруг каждой точки.
pub(super) fn led_glow(alpha: &mut [u8], w: i32, h: i32, r: i32) {
    let mut g = alpha.to_vec();
    for _ in 0..3 {
        box_blur(&mut g, w, h, r);
    }
    for i in 0..alpha.len() {
        let a = alpha[i] as u32;
        let gv = (g[i] as u32 * 2).min(255) * 120 / 255; // примерно половина яркости букв
        alpha[i] = (a + gv * (255 - a) / 255).min(255) as u8;
    }
}

/// Быстрое «прямоугольное» размытие (3 прохода ≈ гауссово).
pub(super) fn box_blur(buf: &mut [u8], w: i32, h: i32, r: i32) {
    if r <= 0 {
        return;
    }
    let (w, h, r) = (w as usize, h as usize, r as usize);
    let div = (2 * r + 1) as u32;
    let mut tmp = vec![0u8; buf.len()];
    for y in 0..h {
        let row = &buf[y * w..(y + 1) * w];
        let mut sum: u32 = row[..r.min(w)].iter().map(|&v| v as u32).sum();
        for x in 0..w {
            if x + r < w {
                sum += row[x + r] as u32;
            }
            if x > r {
                sum -= row[x - r - 1] as u32;
            }
            tmp[y * w + x] = (sum / div) as u8;
        }
    }
    for x in 0..w {
        let mut sum: u32 = (0..r.min(h)).map(|y| tmp[y * w + x] as u32).sum();
        for y in 0..h {
            if y + r < h {
                sum += tmp[(y + r) * w + x] as u32;
            }
            if y > r {
                sum -= tmp[(y - r - 1) * w + x] as u32;
            }
            buf[y * w + x] = (sum / div) as u8;
        }
    }
}

/// Для тестов (и соседних модулей): короткая контрольная сумма точек (FNV-1a) — чтобы поймать любое
/// изменение картинки, не храня саму картинку.
#[cfg(test)]
pub(super) fn fnv(px: &[u32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in px {
        for b in p.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(a: &[u8]) -> u32 {
        a.iter().map(|&v| v as u32).sum()
    }

    fn fnv8(a: &[u8]) -> u64 {
        fnv(&a.iter().map(|&v| v as u32).collect::<Vec<_>>())
    }

    #[test]
    fn luma_of_colors() {
        assert_eq!((luma(0x000000), luma(0xFFFFFF)), (0, 255));
        // зелёный для глаза самый яркий, синий — самый тёмный
        assert_eq!((luma(0xFF0000), luma(0x00FF00), luma(0x0000FF)), (76, 149, 29));
        // порог «тёмного» текста — 110: цвет «авто» для светлых обоев под него попадает
        assert!(luma(0x1C1E22) < 110 && luma(0xFFAA00) >= 110);
    }

    // маска 4×4 → одна точка: прозрачность = доля закрашенных точек квадрата
    #[test]
    fn downsample_counts_dots() {
        // результат 2×1: маска 8×4 точки, строка маски — 4 байта (выравнивание)
        let stride = 4;
        let mut mask = vec![0u8; stride * 4];
        assert_eq!(downsample(&mask, stride, 2, 1), [0, 0]);
        for row in 0..4 {
            mask[row * stride] = 0xF0; // левые четыре точки каждой строки
        }
        assert_eq!(downsample(&mask, stride, 2, 1), [255, 0]);
        mask[0] = 0xFF;
        mask[stride] = 0xFF; // у правой точки закрашены две строки из четырёх
        assert_eq!(downsample(&mask, stride, 2, 1), [255, 127]);
        let mut one = vec![0u8; stride * 4];
        one[2 * stride] = 0x01; // одна точка из шестнадцати
        assert_eq!(downsample(&one, stride, 2, 1), [0, 15]);
    }

    #[test]
    fn downsample_rows_and_columns() {
        // результат 3×2: маска 12×8 точек, строка — 4 байта
        let stride = 4;
        let mut mask = vec![0u8; stride * 8];
        for row in 4..8 {
            mask[row * stride + 1] = 0xF0; // третья точка результата (x = 2), вторая строка
        }
        assert_eq!(downsample(&mask, stride, 3, 2), [0, 0, 0, 0, 0, 255]);
    }

    #[test]
    fn blur_zero_radius_keeps_picture() {
        let orig: Vec<u8> = (0..30).map(|i| (i * 7) as u8).collect();
        let mut a = orig.clone();
        box_blur(&mut a, 6, 5, 0);
        assert_eq!(a, orig);
        box_blur(&mut a, 6, 5, -3);
        assert_eq!(a, orig);
    }

    // точка «расплывается» в квадрат, а сумма яркости сохраняется (вдали от краёв)
    #[test]
    fn blur_spreads_and_keeps_sum() {
        let mut a = vec![0u8; 7 * 7];
        a[3 * 7 + 3] = 252; // делится на 9 без остатка
        box_blur(&mut a, 7, 7, 1);
        assert_eq!(sum(&a), 252);
        for y in 0..7 {
            for x in 0..7 {
                let inside = (2..=4).contains(&x) && (2..=4).contains(&y);
                assert_eq!(a[y * 7 + x], if inside { 28 } else { 0 }, "точка ({x}, {y})");
            }
        }
    }

    // у края окно размытия выходит за картинку, а делится на полный размер — край темнеет
    // (поэтому подложка читает обои с запасом вокруг)
    #[test]
    fn blur_darkens_edges() {
        let mut a = vec![90u8; 9 * 9];
        box_blur(&mut a, 9, 9, 1);
        assert_eq!((a[4 * 9 + 4], a[4 * 9], a[4], a[0], a[80]), (90, 60, 60, 40, 40));
        // ярче исходного размытие ничего не делает
        assert!(a.iter().all(|&v| v <= 90));
    }

    #[test]
    fn blur_radius_bigger_than_picture() {
        let mut a = vec![200u8; 3 * 2];
        box_blur(&mut a, 3, 2, 10);
        assert!(a.iter().all(|&v| v < 200));
        let mut one = vec![255u8];
        box_blur(&mut one, 1, 1, 4);
        assert_eq!(one, [3]); // 255 / 9 / 9
    }

    #[test]
    fn bbox_of_visible_points() {
        let mut a = vec![0u8; 8 * 6];
        assert!(bbox(&a, 8, 6).is_none());
        a[5] = 6; // почти прозрачное не считается
        assert!(bbox(&a, 8, 6).is_none());
        a[2 * 8 + 3] = 7;
        let r = bbox(&a, 8, 6).unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (3, 2, 4, 3));
        a[4 * 8 + 6] = 255;
        a[8] = 100;
        let r = bbox(&a, 8, 6).unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 1, 7, 5));
    }

    // цвет хранится умноженным на прозрачность: ни один канал не бывает больше неё
    #[test]
    fn pixels_are_premultiplied() {
        let alpha: Vec<u8> = (0..=255).collect();
        let text: Vec<u8> = (0..=255u32).map(|i| (i / 2) as u8).collect();
        for color in [0xFFFFFF, 0x1C1E22, 0xFFAA00, 0x22CCFF, 0x000000] {
            for text_a in [None, Some(text.as_slice())] {
                let mut px = vec![0u32; 256];
                write_pixels(&mut px, &alpha, text_a, color);
                for (i, p) in px.iter().enumerate() {
                    let a = p >> 24;
                    assert_eq!(a, i as u32);
                    assert!(
                        ((p >> 16) & 0xFF) <= a && ((p >> 8) & 0xFF) <= a && (p & 0xFF) <= a,
                        "цвет {color:06X}, точка {i}: {p:08X}"
                    );
                }
            }
        }
    }

    #[test]
    fn pixel_colors() {
        let one = |alpha: u8, text_a: Option<u8>, color: u32| {
            let mut px = [0u32];
            let t = text_a.map(|t| [t]);
            write_pixels(&mut px, &[alpha], t.as_ref().map(|t| t.as_slice()), color);
            px[0]
        };
        // без тени: цвет текста, умноженный на прозрачность
        assert_eq!(one(255, None, 0xFF8000), 0xFFFF8000);
        assert_eq!(one(128, None, 0xFF8000), 0x80804000);
        assert_eq!(one(0, None, 0xFFFFFF), 0);
        // только тень (текста в точке нет): под светлым текстом она чёрная, под тёмным — светлая
        assert_eq!(one(128, Some(0), 0xFFFFFF), 0x80000000);
        assert_eq!(one(128, Some(0), 0x1C1E22), 0x80757575);
        // текст поверх тени: цвет текста + остаток тени
        assert_eq!(one(255, Some(255), 0xFFFFFF), 0xFFFFFFFF);
        assert_eq!(one(200, Some(100), 0xFFFFFF), 0xC8646464);
    }

    #[test]
    fn shadow_is_shifted_copy() {
        let (w, h) = (12, 12);
        let mut a = vec![0u8; (w * h) as usize];
        a[(5 * w + 5) as usize] = 255;
        let (text, sb) = add_shadow(&mut a, w, h, 2, 0, false);
        // буква на месте, тень — на 2 точки вниз-вправо, плотностью 150 из 255
        assert_eq!((a[(5 * w + 5) as usize], a[(7 * w + 7) as usize]), (255, 150));
        assert_eq!(sum(&a), 255 + 150);
        // «чистый текст» — только буква (по нему выбирается цвет)
        assert_eq!((text[(5 * w + 5) as usize], sum(&text)), (255, 255));
        let sb = sb.unwrap();
        assert_eq!((sb.left, sb.top, sb.right, sb.bottom), (7, 7, 8, 8));
    }

    #[test]
    fn halo_surrounds_text() {
        let (w, h) = (15, 15);
        let mut a = vec![0u8; (w * h) as usize];
        a[(7 * w + 7) as usize] = 255;
        let before = a.clone();
        let (_, sb) = add_shadow(&mut a, w, h, 0, 1, true);
        // ореол без сдвига: симметричен вокруг буквы и нигде не убавляет прозрачность
        assert!(a.iter().zip(&before).all(|(now, was)| now >= was));
        assert_eq!(a[(7 * w + 6) as usize], a[(7 * w + 8) as usize]);
        assert_eq!(a[(6 * w + 7) as usize], a[(8 * w + 7) as usize]);
        assert!(a[(7 * w + 8) as usize] > 0);
        let sb = sb.unwrap();
        assert_eq!((sb.left + sb.right, sb.top + sb.bottom), (15, 15), "рамка ореола — по центру");
        // пустая картинка — тени нет
        let mut empty = vec![0u8; 16];
        assert!(add_shadow(&mut empty, 4, 4, 1, 1, false).1.is_none());
    }

    #[test]
    fn outline_hollows_filled_shape() {
        let (w, h) = (40, 30);
        let filled = |x: usize, y: usize| x > 8 && x < 30 && y > 6 && y < 24;
        let mut a: Vec<u8> = (0..w * h).map(|i| if filled(i % w, i / w) { 255 } else { 0 }).collect();
        outline_region(
            &mut a,
            w as i32,
            RECT {
                left: 2,
                top: 2,
                right: 38,
                bottom: 28,
            },
            2,
        );
        // середина пустая, обводка толщиной 2 осталась, снаружи ничего не появилось
        assert_eq!(a[15 * w + 20], 0);
        assert_eq!((a[15 * w + 9], a[15 * w + 10], a[15 * w + 11]), (255, 255, 0));
        assert_eq!((a[7 * w + 20], a[8 * w + 20], a[9 * w + 20]), (255, 255, 0));
        assert!((0..w * h).all(|i| filled(i % w, i / w) || a[i] == 0));
        assert_eq!(fnv8(&a), 0xc7e2_7974_acda_70c5, "обводка изменилась");
        led_glow(&mut a, w as i32, h as i32, 2);
        assert_eq!(fnv8(&a), 0x7e3d_02e7_7f4b_eda5, "свечение изменилось");
    }

    #[test]
    fn outline_ignores_empty_rect() {
        let orig = vec![200u8; 10 * 10];
        let mut a = orig.clone();
        // строка целиком за краем холста даёт «вывернутый» прямоугольник — ничего не трогаем и не падаем
        outline_region(
            &mut a,
            10,
            RECT {
                left: 8,
                top: 2,
                right: 3,
                bottom: 6,
            },
            2,
        );
        outline_region(
            &mut a,
            10,
            RECT {
                left: 2,
                top: 6,
                right: 6,
                bottom: 6,
            },
            2,
        );
        assert_eq!(a, orig);
    }

    #[test]
    fn glow_only_adds_light() {
        let (w, h) = (20, 20);
        let mut a = vec![0u8; w * h];
        a[10 * w + 10] = 255;
        let before = a.clone();
        led_glow(&mut a, w as i32, h as i32, 2);
        assert!(a.iter().zip(&before).all(|(now, was)| now >= was));
        assert_eq!(a[10 * w + 10], 255);
        assert!(a[10 * w + 11] > 0 && a[10 * w + 11] < 255, "рядом с точкой — мягкий свет");
        assert_eq!(a[0], 0, "далеко от точки — темно");
    }

    // эталон: размытие и цвет считаются в целых числах — результат обязан совпадать бит в бит
    #[test]
    fn golden_blur_and_pixels() {
        let mut a: Vec<u8> = (0..40 * 30).map(|i| ((i * 37 + (i / 40) * 11) % 251) as u8).collect();
        box_blur(&mut a, 40, 30, 4);
        assert_eq!(fnv8(&a), 0xc581_093c_2505_5515);
        let alpha: Vec<u8> = (0..=255).collect();
        let text: Vec<u8> = (0..=255u32).map(|i| (i / 2) as u8).collect();
        let mut out = vec![0u32; 256];
        write_pixels(&mut out, &alpha, Some(&text), 0x1C1E22);
        assert_eq!(fnv(&out), 0xf984_b210_3135_343a);
        write_pixels(&mut out, &alpha, Some(&text), 0xFFAA00);
        assert_eq!(fnv(&out), 0x892f_b766_5cc7_f1ed);
        write_pixels(&mut out, &alpha, None, 0x22CCFF);
        assert_eq!(fnv(&out), 0x39ae_7bc5_2954_3da6);
    }
}
