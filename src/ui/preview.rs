// Миниатюры обоев и предпросмотр часов: уменьшенные обои основного монитора и часы поверх них,
// собранные тем же кодом, что рисует часы на рабочем столе.
use super::{Img, Preview, State, Thumb, Thumbs};
use crate::config::{Backdrop, Config};
use crate::{bg, clock, config, weather};
use windows_sys::Win32::Foundation::RECT;

/// Миниатюра фона монитора `mon` размером w×h: готовая из запаса или собранная сейчас.
pub(super) fn get_thumb<'a>(thumbs: &'a mut Thumbs, cache: &std::path::Path, mon: usize, w: i32, h: i32) -> Option<&'a Img> {
    if !thumbs.iter().any(|t| t.mon == mon && t.w == w && t.h == h) {
        // не копим: при растягивании окна размер меняется на каждый пиксель — без предела
        // миниатюр набегали бы сотни мегабайт; восьми хватает на все разделы сразу
        if thumbs.len() >= 8 {
            thumbs.remove(0);
        }
        let px = bg::thumbnail(&bg::file_for(cache, mon), w, h).unwrap_or_default();
        thumbs.push(Thumb {
            mon,
            w,
            h,
            img: Img { w, h, px },
        });
    }
    thumbs.iter().find(|t| t.mon == mon && t.w == w && t.h == h).map(|t| &t.img)
}

/// Предпросмотр: уменьшенные обои основного монитора и часы поверх них, как на рабочем столе.
pub(super) fn build_preview(st: &mut State, cfg: &Config, cache: &std::path::Path, w: i32, h: i32, wx: Option<&weather::Weather>) {
    // слишком маленькое (например, свёрнутое) окно — предпросмотр не строим
    if w < 16 || h < 16 {
        return;
    }
    // SAFETY: SYSTEMTIME — простая структура из чисел, нули для неё корректны.
    let mut now: clock::SysTime = unsafe { std::mem::zeroed() };
    // SAFETY: GetLocalTime заполняет переданную структуру целиком.
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut now) };
    let minute = now.wHour * 60 + now.wMinute;
    let wkey = format!("{:?}", wx);
    if let Some(p) = &st.preview {
        if p.cfg == *cfg && p.minute == minute && p.w == w && p.h == h && p.weather == wkey {
            return;
        }
    }
    let mut img = get_thumb(&mut st.thumbs, cache, 0, w, h)
        .map(|t| Img {
            w: t.w,
            h: t.h,
            px: t.px.clone(),
        })
        .unwrap_or(Img {
            w,
            h,
            px: vec![0xFF20_2228; (w * h) as usize],
        });
    if img.px.is_empty() {
        img.px = vec![0xFF20_2228; (w * h) as usize];
    }
    let frames = preview_frames(st, cfg, &now, w, h, wx);
    // фон для подложки берём из чистой миниатюры (до наложения часов)
    let base = img.px.clone();
    let reader = |rx: i32, ry: i32, rw: i32, rh: i32, out: &mut [u32]| -> bool {
        for yy in 0..rh {
            for xx in 0..rw {
                // за краем — крайние точки миниатюры (как на рабочем столе: без тёмной каймы у подложки)
                let (sx, sy) = ((rx + xx).clamp(0, w - 1), (ry + yy).clamp(0, h - 1));
                out[(yy * rw + xx) as usize] = base.get((sy * w + sx) as usize).copied().unwrap_or(0);
            }
        }
        true
    };
    for (fr, (x, y)) in frames {
        // подложка — по тем же правилам, что на рабочем столе
        let (tw, th) = (fr.text.right - fr.text.left, fr.text.bottom - fr.text.top);
        let mut under = vec![0u32; (tw.max(1) * th.max(1)) as usize];
        reader(
            x + (fr.text.left - fr.all.left),
            y + (fr.text.top - fr.all.top),
            tw.max(1),
            th.max(1),
            &mut under,
        );
        let (light, dark) = clock::split_of(&under);
        let plate_on = cfg.backdrop == Backdrop::On || (cfg.backdrop == Backdrop::Auto && light > 0.15 && dark > 0.15);
        let text_dark = cfg.color != config::COLOR_AUTO
            && ((cfg.color >> 16 & 0xFF) * 299 + (cfg.color >> 8 & 0xFF) * 587 + (cfg.color & 0xFF) * 114) / 1000 < 110;
        let plate = if plate_on {
            Some(clock::Plate::for_height(h, !text_dark, cfg.backdrop_opacity))
        } else {
            None
        };
        let (lpx, lr) = clock::make_layer(&fr, x, y, plate.as_ref(), &reader, None);
        blend(&mut img.px, w, h, &lpx, &lr, cfg.opacity);
    }
    st.preview = Some(Preview {
        cfg: cfg.clone(),
        minute,
        w,
        h,
        weather: wkey,
        img,
    });
}

/// Слои как на рабочем столе основного монитора: часы и (если включена) погода — с местом каждого.
fn preview_frames(
    st: &mut State,
    cfg: &Config,
    now: &clock::SysTime,
    w: i32,
    h: i32,
    wx: Option<&weather::Weather>,
) -> Vec<(clock::Frame, (i32, i32))> {
    let mons = clock::monitors();
    let m = mons[0];
    let (mw, mh) = ((m.rect.right - m.rect.left).max(1), (m.rect.bottom - m.rect.top).max(1));
    let sx = |v: i32| ((v - m.rect.left) as i64 * w as i64 / mw as i64) as i32;
    let sy = |v: i32| ((v - m.rect.top) as i64 * h as i64 / mh as i64) as i32;
    let work = RECT {
        left: sx(m.work.left),
        top: sy(m.work.top),
        right: sx(m.work.right),
        bottom: sy(m.work.bottom),
    };
    let mut c2 = cfg.clone();
    if c2.color == config::COLOR_AUTO {
        c2.color = 0xFFFFFF;
    }
    let mut frames = Vec::new();
    if cfg.clock && clock::clock_targets(cfg, &mons).contains(&0) {
        if let Some(fr) = clock::compose(&c2, now, (w, h), &mut st.clock_fonts) {
            let pos = clock::place(&c2, &fr, (w, h), work);
            frames.push((fr, pos));
        }
    }
    if let Some(wd) = wx.filter(|_| cfg.weather && clock::weather_targets(cfg, &mons).contains(&0)) {
        if let Some(fr) = clock::compose_weather(&c2, now, (w, h), &mut st.clock_fonts, wd) {
            let pos = clock::place_at(&fr, (w, h), work, cfg.weather_position, 0, 0);
            frames.push((fr, pos));
        }
    }
    frames
}

/// Накладывает слой (часы или погоду вместе с подложкой) на картинку предпросмотра w×h.
/// `lpx` — точки слоя, `lr` — его место на картинке, `opacity` — непрозрачность часов в процентах.
fn blend(px: &mut [u32], w: i32, h: i32, lpx: &[u32], lr: &RECT, opacity: u32) {
    let lw = lr.right - lr.left;
    let op = opacity.clamp(10, 100);
    for row in 0..(lr.bottom - lr.top) {
        for col in 0..lw {
            let (dx, dy) = (lr.left + col, lr.top + row);
            if dx < 0 || dy < 0 || dx >= w || dy >= h {
                continue;
            }
            let s = lpx[(row * lw + col) as usize];
            let a = (s >> 24) * op / 100;
            if a == 0 {
                continue;
            }
            let d = &mut px[(dy * w + dx) as usize];
            let mix = |sh: u32| -> u32 { (((s >> sh) & 0xFF) * op / 100 + ((*d >> sh) & 0xFF) * (255 - a) / 255).min(255) };
            *d = 0xFF00_0000 | (mix(16) << 16) | (mix(8) << 8) | mix(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Временная папка теста: своя у каждого теста и процесса; удаляется, когда тест закончился.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> TempDir {
            let dir = std::env::temp_dir().join(format!("hora-ui-preview-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            TempDir(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Кладёт в папку файл фона монитора `mon`: одноцветная картинка w×h (формат — см. bg.rs).
    fn write_bg(dir: &TempDir, mon: usize, w: i32, h: i32, bgr: [u8; 3]) {
        let mut v = b"WCBG".to_vec();
        v.extend_from_slice(&w.to_le_bytes());
        v.extend_from_slice(&h.to_le_bytes());
        for _ in 0..w * h {
            v.extend_from_slice(&[bgr[0], bgr[1], bgr[2], 0]);
        }
        std::fs::write(bg::file_for(&dir.0, mon), v).unwrap();
    }

    #[test]
    fn thumbnail_is_built_once_and_reused() {
        let dir = TempDir::new("reuse");
        write_bg(&dir, 0, 16, 16, [0x30, 0x20, 0x10]);
        let mut thumbs: Thumbs = Vec::new();
        let img = get_thumb(&mut thumbs, &dir.0, 0, 4, 4).expect("миниатюра есть");
        assert_eq!((img.w, img.h), (4, 4));
        assert_eq!(img.px, vec![0xFF10_2030; 16]);
        // файл фона убрали, а миниатюра того же размера по-прежнему отдаётся — из запаса
        std::fs::remove_file(bg::file_for(&dir.0, 0)).unwrap();
        assert_eq!(get_thumb(&mut thumbs, &dir.0, 0, 4, 4).unwrap().px, vec![0xFF10_2030; 16]);
        assert_eq!(thumbs.len(), 1);
        // другой размер или другой монитор — отдельная миниатюра
        get_thumb(&mut thumbs, &dir.0, 0, 8, 4);
        get_thumb(&mut thumbs, &dir.0, 1, 4, 4);
        assert_eq!(thumbs.len(), 3);
    }

    #[test]
    fn missing_background_gives_an_empty_thumbnail() {
        let dir = TempDir::new("missing");
        let mut thumbs: Thumbs = Vec::new();
        let img = get_thumb(&mut thumbs, &dir.0, 3, 32, 18).expect("запись создаётся и без файла");
        assert_eq!((img.w, img.h), (32, 18));
        assert!(img.px.is_empty(), "точек нет — рисовать такую картинку кисть не станет");
    }

    #[test]
    fn only_the_eight_latest_thumbnails_are_kept() {
        let dir = TempDir::new("limit");
        let mut thumbs: Thumbs = Vec::new();
        // окно растягивают: размер миниатюры меняется на каждый пиксель
        for w in 100..120 {
            get_thumb(&mut thumbs, &dir.0, 0, w, 50);
            assert!(thumbs.len() <= 8, "ширина {w}: в запасе {}", thumbs.len());
        }
        let kept: Vec<i32> = thumbs.iter().map(|t| t.w).collect();
        assert_eq!(
            kept,
            (112..120).collect::<Vec<i32>>(),
            "остались последние восемь, самые старые ушли"
        );
    }

    #[test]
    fn opaque_layer_replaces_the_picture_under_it() {
        let mut px = vec![0xFF10_2030u32; 4 * 4];
        let layer = vec![0xFFAA_BBCCu32; 2 * 2];
        blend(
            &mut px,
            4,
            4,
            &layer,
            &RECT {
                left: 1,
                top: 1,
                right: 3,
                bottom: 3,
            },
            100,
        );
        for y in 0..4 {
            for x in 0..4 {
                let inside = (1..3).contains(&x) && (1..3).contains(&y);
                assert_eq!(px[y * 4 + x], if inside { 0xFFAA_BBCC } else { 0xFF10_2030 }, "точка {x},{y}");
            }
        }
    }

    #[test]
    fn transparent_layer_changes_nothing() {
        let mut px = vec![0xFF10_2030u32; 4];
        blend(
            &mut px,
            2,
            2,
            &[0u32; 4],
            &RECT {
                left: 0,
                top: 0,
                right: 2,
                bottom: 2,
            },
            100,
        );
        assert_eq!(px, [0xFF10_2030; 4]);
    }

    #[test]
    fn half_transparent_layer_and_clock_opacity_mix_with_the_picture() {
        // слой хранит цвет уже умноженным на непрозрачность: белый наполовину = 0x80808080
        let mut px = vec![0xFF00_0000u32, 0xFFFF_FFFF];
        blend(
            &mut px,
            2,
            1,
            &[0x8080_8080, 0x8080_8080],
            &RECT {
                left: 0,
                top: 0,
                right: 2,
                bottom: 1,
            },
            100,
        );
        assert_eq!(px[0], 0xFF80_8080, "на чёрном — серый");
        assert_eq!(px[1], 0xFFFF_FFFF, "на белом белое остаётся белым (255 — потолок)");
        // непрозрачность часов 50 %: плотный белый слой ложится наполовину
        let mut px = vec![0xFF00_0000u32];
        blend(
            &mut px,
            1,
            1,
            &[0xFFFF_FFFF],
            &RECT {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            },
            50,
        );
        assert_eq!(px[0], 0xFF7F_7F7F);
        // меньше 10 % не бывает (совсем невидимые часы — это «выключено»), больше 100 — тоже
        let mut low = vec![0xFF00_0000u32];
        blend(
            &mut low,
            1,
            1,
            &[0xFFFF_FFFF],
            &RECT {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            },
            0,
        );
        assert_eq!(low[0], 0xFF19_1919);
        let mut high = vec![0xFF00_0000u32];
        blend(
            &mut high,
            1,
            1,
            &[0xFFFF_FFFF],
            &RECT {
                left: 0,
                top: 0,
                right: 1,
                bottom: 1,
            },
            500,
        );
        assert_eq!(high[0], 0xFFFF_FFFF);
    }

    #[test]
    fn layer_sticking_out_of_the_picture_is_cut() {
        // слой 3×3 с углом в точке (-1, -1) картинки 2×2: видна только его правая нижняя часть
        let mut px = vec![0xFF00_0000u32; 4];
        let layer: Vec<u32> = (0..9).map(|i| 0xFF00_0000 | (i as u32 + 1)).collect();
        blend(
            &mut px,
            2,
            2,
            &layer,
            &RECT {
                left: -1,
                top: -1,
                right: 2,
                bottom: 2,
            },
            100,
        );
        assert_eq!(px, [0xFF00_0005, 0xFF00_0006, 0xFF00_0008, 0xFF00_0009]);
        // слой целиком за краем — ничего не меняется и ничего не падает
        let mut px = vec![0xFF00_0000u32; 4];
        blend(
            &mut px,
            2,
            2,
            &layer,
            &RECT {
                left: 5,
                top: 5,
                right: 8,
                bottom: 8,
            },
            100,
        );
        blend(
            &mut px,
            2,
            2,
            &layer,
            &RECT {
                left: -9,
                top: -9,
                right: -6,
                bottom: -6,
            },
            100,
        );
        assert_eq!(px, [0xFF00_0000; 4]);
    }
}
