// Отрисовка часов в память: строки стиля → крупная чёрно-белая маска → сглаженная прозрачность →
// обводка, циферблат, свечение, тень → готовый кадр (32 бита на точку, цвет умножен на прозрачность).
use super::dial::draw_dial;
use super::fonts::{measure, FontStore, Measured};
use super::layout::{align_of, arrange, Item};
use super::raster::{add_shadow, bbox, downsample, led_glow, outline_region, write_pixels};
use super::styles::{build, Layout, Line};
use super::weather_widget::build_weather;
use super::SysTime;
use crate::config::{Config, Position, Style};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

/// Готовый кадр: картинка в памяти (DIB) + прямоугольники текста и всего изображения с тенью.
pub struct Frame {
    pub(super) dc: HDC,
    pub(super) bmp: HBITMAP,
    pub(super) old: HGDIOBJ,
    pub bits: *mut u32,
    pub w: i32,
    pub h: i32,
    pub text: RECT,
    pub all: RECT,
}

impl Drop for Frame {
    fn drop(&mut self) {
        // SAFETY: dc, bmp и old принадлежат только этому кадру (созданы в compose_with / new_canvas).
        // Сначала возвращаем в контекст прежнюю картинку, потом удаляем свою — так требует GDI.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp as _);
            DeleteDC(self.dc);
        }
    }
}

impl Frame {
    /// Точки кадра по строкам сверху вниз (BGRA, цвет уже умножен на прозрачность).
    pub fn pixels(&self) -> &[u32] {
        // SAFETY: bits — память картинки w×h по 4 байта; она жива, пока жив bmp, а его держит сам кадр
        unsafe { std::slice::from_raw_parts(self.bits, (self.w * self.h) as usize) }
    }
}

/// Рисует часы в память. `area` — размеры монитора (ширина, высота).
pub fn compose(cfg: &Config, st: &SysTime, area: (i32, i32), fonts: &mut FontStore) -> Option<Frame> {
    let base_k = area.1 as f32 * cfg.scale as f32 / 100.0;
    compose_with(cfg, st, area, fonts, base_k, cfg.position, &|k| build(cfg, st, k))
}

/// Виджет погоды — рисуется тем же способом, что и часы.
pub fn compose_weather(cfg: &Config, st: &SysTime, area: (i32, i32), fonts: &mut FontStore, w: &crate::weather::Weather) -> Option<Frame> {
    let base_k = area.1 as f32 * cfg.weather_scale as f32 / 100.0;
    compose_with(cfg, st, area, fonts, base_k, cfg.weather_position, &|k| build_weather(cfg, w, k))
}

/// Во сколько раз крупнее рисуем текст перед уменьшением (4×4 точки → 1, это 17 уровней сглаживания).
const SS: i32 = 4;

/// Чёрно-белый DIB (1 бит на точку): палитра из чёрного и белого.
#[repr(C)]
struct MonoInfo {
    hdr: BITMAPINFOHEADER,
    colors: [u32; 2],
}

/// Что рисовать: строки стиля, их замеры (со шрифтами), расставленные элементы и размер (в крупных точках).
struct Scene<'a> {
    lines: &'a [&'a Line],
    ms: &'a [Measured],
    items: &'a [Item],
    w: i32,
    h: i32,
}

/// Холст в обычных точках: ширина, высота, поле вокруг текста и размер самого крупного шрифта.
struct Canvas {
    cw: i32,
    ch: i32,
    m: i32,
    max_px: i32,
}

/// Тень: жёсткая ли она, сила размытия и сдвиг вниз-вправо (в обычных точках).
struct Shadow {
    hard: bool,
    blur: i32,
    off: i32,
}

fn compose_with(
    cfg: &Config,
    st: &SysTime,
    area: (i32, i32),
    fonts: &mut FontStore,
    base_k: f32,
    position: Position,
    build: &dyn Fn(f32) -> Layout,
) -> Option<Frame> {
    // Всё раскладываем и рисуем в SS раз крупнее (координаты «_s»), потом уменьшаем с усреднением.
    let max_w = (area.0 as f32 * 0.9) as i32 * SS;
    let mut k = base_k;
    // SAFETY: создаём свой контекст в памяти; дальше он либо уходит в Frame, либо удаляется здесь же
    let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    if dc.is_null() {
        return None;
    }
    // до трёх попыток: если надпись шире экрана — уменьшаем и раскладываем заново
    for _ in 0..3 {
        let layout = build(k * SS as f32);
        let all_lines = layout.lines();
        for l in &all_lines {
            fonts.ensure(&l.font.face);
        }
        let ms: Vec<Measured> = all_lines.iter().map(|l| measure(dc, l)).collect();
        let (items, w, h) = arrange(&layout, &ms, align_of(position));
        if w > max_w && k > base_k * 0.4 {
            delete_fonts(&ms);
            k *= max_w as f32 / w as f32 * 0.97;
            continue;
        }
        return rasterize(
            cfg,
            st,
            area.1,
            dc,
            &Scene {
                lines: &all_lines,
                ms: &ms,
                items: &items,
                w,
                h,
            },
        );
    }
    // SAFETY: dc создан выше и никому не передан
    unsafe { DeleteDC(dc) };
    None
}

/// Удаляет шрифты, созданные при замере строк.
fn delete_fonts(ms: &[Measured]) {
    for m in ms {
        // SAFETY: шрифт создан в measure и сейчас не выбран ни в один контекст (после рисования возвращаем прежний)
        unsafe { DeleteObject(m.font as _) };
    }
}

/// Рисует расставленные строки в кадр. Контекст `dc` переходит к кадру (при неудаче удаляется здесь),
/// шрифты из `scene.ms` удаляются в любом случае.
fn rasterize(cfg: &Config, st: &SysTime, area_h: i32, dc: HDC, scene: &Scene) -> Option<Frame> {
    // --- холст с запасом под выносные элементы букв и тень (в обычном размере) ---
    let max_px = scene.lines.iter().map(|l| l.font.px).max().unwrap_or(10) / SS;
    let sh = shadow_spec(cfg, area_h, max_px);
    let m = max_px * 6 / 10 + sh.blur * 3 + sh.off;
    let cv = Canvas {
        cw: (scene.w + SS - 1) / SS + m * 2,
        ch: (scene.h + SS - 1) / SS + m * 2,
        m,
        max_px,
    };
    // 1) текст — в крупную чёрно-белую маску; 2) маска — в прозрачность обычного размера
    let Some(mut alpha) = text_alpha(dc, scene, &cv) else {
        // SAFETY: dc создан в compose_with и больше нигде не используется
        unsafe { DeleteDC(dc) };
        return None;
    };
    // 3) итоговая картинка в обычном размере (32 бита на точку, с прозрачностью)
    let Some((bmp, old, bits)) = new_canvas(dc, cv.cw, cv.ch) else {
        // SAFETY: то же — контекст наш, картинка в него не выбрана
        unsafe { DeleteDC(dc) };
        return None;
    };
    effects(cfg, st, scene, &cv, &mut alpha);
    let text = bbox(&alpha, cv.cw, cv.ch).unwrap_or(RECT {
        left: 0,
        top: 0,
        right: 1,
        bottom: 1,
    });
    let mut all = text;
    // SAFETY: bits — память только что созданной картинки cw×ch по 4 байта (alpha той же длины cw·ch).
    // Она жива, пока жив bmp (дальше его держит Frame), и других ссылок на неё сейчас нет.
    let px = unsafe { std::slice::from_raw_parts_mut(bits, alpha.len()) };
    if cfg.shadow {
        let (text_a, shadow_box) = add_shadow(&mut alpha, cv.cw, cv.ch, sh.off, sh.blur, cfg.halo && !sh.hard);
        if let Some(sb) = shadow_box {
            all = RECT {
                left: all.left.min(sb.left),
                top: all.top.min(sb.top),
                right: all.right.max(sb.right),
                bottom: all.bottom.max(sb.bottom),
            };
        }
        write_pixels(px, &alpha, Some(&text_a), text_color(cfg));
    } else {
        write_pixels(px, &alpha, None, text_color(cfg));
    }
    Some(Frame {
        dc,
        bmp,
        old,
        bits,
        w: cv.cw,
        h: cv.ch,
        text,
        all,
    })
}

/// Какая нужна тень. `area_h` — высота монитора, `max_px` — размер самого крупного шрифта.
fn shadow_spec(cfg: &Config, area_h: i32, max_px: i32) -> Shadow {
    // «Блочный пиксель»: тень жёсткая — та же форма, сдвинутая вниз-вправо, без размытия
    let hard = cfg.style == Style::Block;
    let blur = if cfg.shadow && !hard {
        ((area_h as f32) * if cfg.halo { 0.0035 } else { 0.0045 }).round().max(2.0) as i32
    } else {
        0
    };
    // обычная тень чуть смещена вниз-вправо; ореол — ровно вокруг букв
    let off = if cfg.shadow && hard {
        // четверть «пикселя» шрифта (пиксель шрифта — десятая часть его размера)
        ((max_px as f32) * 0.025).round().max(2.0) as i32
    } else if cfg.shadow && !cfg.halo {
        (blur / 2).max(1)
    } else {
        0
    };
    Shadow { hard, blur, off }
}

/// Рисует текст и полоски в крупную чёрно-белую маску и уменьшает её до прозрачности 0..255.
/// Шрифты из `scene.ms` здесь удаляются (и при неудаче тоже): после рисования они не нужны.
fn text_alpha(dc: HDC, scene: &Scene, cv: &Canvas) -> Option<Vec<u8>> {
    let (cw_s, ch_s, m_s) = (cv.cw * SS, cv.ch * SS, cv.m * SS);
    // SAFETY: dc — живой контекст от вызывающего. MonoInfo повторяет начало BITMAPINFO (заголовок + палитра
    // из двух цветов, repr(C)), поэтому его адрес можно отдать как BITMAPINFO. Память маски mbits принадлежит
    // картинке mono: читаем её (stride·ch_s байт — ровно размер картинки cw_s×ch_s в 1 бит) до удаления mono
    // и после GdiFlush, когда система закончила в неё рисовать. Прежнюю картинку в контекст возвращаем.
    unsafe {
        let mut mi: MonoInfo = std::mem::zeroed();
        mi.hdr.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        mi.hdr.biWidth = cw_s;
        mi.hdr.biHeight = -ch_s; // сверху вниз
        mi.hdr.biPlanes = 1;
        mi.hdr.biBitCount = 1;
        mi.hdr.biClrUsed = 2;
        mi.colors = [0x0000_0000, 0x00FF_FFFF];
        let mut mbits: *mut c_void = std::ptr::null_mut();
        let mono = CreateDIBSection(
            dc,
            &mi as *const MonoInfo as *const BITMAPINFO,
            DIB_RGB_COLORS,
            &mut mbits,
            std::ptr::null_mut(),
            0,
        );
        if mono.is_null() || mbits.is_null() {
            delete_fonts(scene.ms);
            return None;
        }
        let old_mono = SelectObject(dc, mono as _);
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, 0x00FF_FFFF);
        let white = GetStockObject(WHITE_BRUSH);
        for it in scene.items {
            match it {
                Item::Text { line, x, y } => draw_line(dc, scene.lines[*line], scene.ms[*line].font, x + m_s, y + m_s),
                Item::Bar(r) => {
                    let rr = RECT {
                        left: r.left + m_s,
                        top: r.top + m_s,
                        right: r.right + m_s,
                        bottom: r.bottom + m_s,
                    };
                    FillRect(dc, &rr, white as _);
                }
                Item::Dial { .. } => {}
            }
        }
        delete_fonts(scene.ms);
        GdiFlush();
        // строка маски выровнена до 4 байт
        let stride = (((cw_s + 31) / 32) * 4) as usize;
        let mask = std::slice::from_raw_parts(mbits as *const u8, stride * ch_s as usize);
        let alpha = downsample(mask, stride, cv.cw as usize, cv.ch as usize);
        SelectObject(dc, old_mono);
        DeleteObject(mono as _);
        Some(alpha)
    }
}

/// Выводит строку в маску; у «жирных» строк — несколько раз со сдвигами (утолщение штрихов).
fn draw_line(dc: HDC, l: &Line, font: HFONT, x: i32, y: i32) {
    // SAFETY: dc и font живы (их держит вызывающий); текст — живой срез UTF-16, длина — его же;
    // прежний шрифт в контекст возвращаем
    unsafe {
        let prev = SelectObject(dc, font as _);
        SetTextCharacterExtra(dc, l.spacing);
        let r = (l.font.px as f32 * l.bold).round() as i32;
        if l.text.is_empty() {
            // пустая строка — выводить нечего (и не отдаём системе «пустой» указатель)
        } else if r <= 0 {
            TextOutW(dc, x, y, l.text.as_ptr(), l.text.len() as i32);
        } else {
            // утолщение штрихов: та же строка со сдвигами внутри круга радиуса r
            let step = (r / 4).max(1);
            let mut dy = -r;
            while dy <= r {
                let mut dx = -r;
                while dx <= r {
                    if dx * dx + dy * dy <= r * r {
                        TextOutW(dc, x + dx, y + dy, l.text.as_ptr(), l.text.len() as i32);
                    }
                    dx += step;
                }
                dy += step;
            }
        }
        SelectObject(dc, prev);
    }
}

/// Картинка 32 бита на точку, выбранная в контекст.
/// Возвращает (картинка, что было выбрано в контекст до неё, память точек).
fn new_canvas(dc: HDC, cw: i32, ch: i32) -> Option<(HBITMAP, HGDIOBJ, *mut u32)> {
    // SAFETY: bi — локальная структура с верным размером заголовка; bits заполняет система.
    // Память точек принадлежит картинке и жива, пока картинку не удалят (это делает Frame).
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = cw;
        bi.bmiHeader.biHeight = -ch;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut c_void = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            return None;
        }
        let old = SelectObject(dc, bmp as _);
        Some((bmp, old, bits as *mut u32))
    }
}

/// Доработка прозрачности после текста: обводка «полых» строк, стрелочный циферблат, свечение точек.
fn effects(cfg: &Config, st: &SysTime, scene: &Scene, cv: &Canvas, alpha: &mut [u8]) {
    let (cw, ch, m) = (cv.cw, cv.ch, cv.m);
    for it in scene.items {
        match it {
            // контурные строки: из залитых букв вычитаем «сжатые» — остаётся сглаженная обводка
            Item::Text { line, x, y } if scene.lines[*line].outline => {
                let kk = (scene.lines[*line].font.px as f32 / SS as f32 * 0.018).round().max(2.0) as i32;
                let pad = kk + 4;
                let r = RECT {
                    left: (x / SS + m - pad).max(0),
                    top: (y / SS + m).max(0),
                    right: ((x + scene.ms[*line].width) / SS + m + pad).min(cw),
                    bottom: ((y + scene.ms[*line].height) / SS + m).min(ch),
                };
                outline_region(alpha, cw, r, kk);
            }
            Item::Dial { x, y, r } => {
                let m_s = m * SS;
                let (rr, cx, cy) = (*r as f32 / SS as f32, (x + m_s) as f32 / SS as f32, (y + m_s) as f32 / SS as f32);
                draw_dial(alpha, cw, cx + rr, cy + rr, rr, st, cfg.seconds)
            }
            _ => {}
        }
    }
    // «Пиксельное табло»: точки светятся (радиус — около половины точки шрифта)
    if cfg.style == Style::Pixel && cfg.pixel_glow {
        led_glow(alpha, cw, ch, ((cv.max_px as f32) * 0.05).round().max(1.0) as i32);
    }
}

fn text_color(cfg: &Config) -> u32 {
    if cfg.color == crate::config::COLOR_AUTO {
        0xFFFFFF
    } else {
        cfg.color
    }
}

/// Для тестов (и соседних модулей): кадр w×h с точками f(x, y) и заданными рамками текста и всего изображения.
#[cfg(test)]
pub(super) fn test_frame(w: i32, h: i32, text: RECT, all: RECT, f: impl Fn(i32, i32) -> u32) -> Frame {
    // SAFETY: свой контекст в памяти; дальше он принадлежит кадру
    let dc = unsafe { CreateCompatibleDC(std::ptr::null_mut()) };
    let (bmp, old, bits) = new_canvas(dc, w, h).expect("картинка в памяти создаётся");
    // SAFETY: bits — память только что созданной картинки w×h по 4 байта, других ссылок на неё нет
    let px = unsafe { std::slice::from_raw_parts_mut(bits, (w * h) as usize) };
    for y in 0..h {
        for x in 0..w {
            px[(y * w + x) as usize] = f(x, y);
        }
    }
    Frame {
        dc,
        bmp,
        old,
        bits,
        w,
        h,
        text,
        all,
    }
}

#[cfg(test)]
mod tests {
    use super::super::time::at;
    use super::*;
    use crate::config::{Lang, TimeFormat, COLOR_AUTO};

    fn cfg(style: Style) -> Config {
        Config {
            style,
            lang: Lang::Ru,
            time_format: TimeFormat::H24,
            seconds: false,
            blink_colon: false,
            font: "auto".into(),
            font2: "auto".into(),
            color: 0xFFFFFF,
            shadow: true,
            halo: false,
            scale: 100,
            position: Position::Center,
            ..Config::default()
        }
    }

    fn draw(c: &Config, area: (i32, i32)) -> Frame {
        compose(c, &at("2026-03-07T09:41:05"), area, &mut FontStore::default()).expect("часы рисуются")
    }

    fn inside(inner: &RECT, outer: &RECT) -> bool {
        inner.left >= outer.left && inner.top >= outer.top && inner.right <= outer.right && inner.bottom <= outer.bottom
    }

    #[test]
    fn shadow_kinds() {
        let spec = |c: &Config| {
            let s = shadow_spec(c, 1080, 100);
            (s.hard, s.blur, s.off)
        };
        // обычная тень: мягкая и чуть сдвинута
        assert_eq!(spec(&cfg(Style::Hero)), (false, 5, 2));
        // ореол: плотнее к буквам и без сдвига
        assert_eq!(
            spec(&Config {
                halo: true,
                ..cfg(Style::Hero)
            }),
            (false, 4, 0)
        );
        // «блочный пиксель»: жёсткая тень-копия без размытия (сдвиг — от размера шрифта, но не меньше 2)
        assert_eq!(spec(&cfg(Style::Block)), (true, 0, 3));
        assert_eq!(shadow_spec(&cfg(Style::Block), 1080, 20).off, 2);
        // тень выключена
        assert_eq!(
            spec(&Config {
                shadow: false,
                ..cfg(Style::Hero)
            }),
            (false, 0, 0)
        );
        assert_eq!(
            spec(&Config {
                shadow: false,
                ..cfg(Style::Block)
            }),
            (true, 0, 0)
        );
        // на маленьком экране размытие не меньше 2
        assert_eq!(shadow_spec(&cfg(Style::Hero), 200, 20).blur, 2);
    }

    #[test]
    fn auto_color_draws_white() {
        assert_eq!(
            text_color(&Config {
                color: COLOR_AUTO,
                ..cfg(Style::Hero)
            }),
            0xFFFFFF
        );
        assert_eq!(
            text_color(&Config {
                color: 0x22CCFF,
                ..cfg(Style::Hero)
            }),
            0x22CCFF
        );
    }

    // каждый стиль рисуется: текст лежит внутри кадра, цвет умножен на прозрачность
    #[test]
    fn every_style_composes() {
        for &style in Style::ALL {
            let fr = draw(&cfg(style), (1280, 720));
            let whole = RECT {
                left: 0,
                top: 0,
                right: fr.w,
                bottom: fr.h,
            };
            assert!(
                fr.text.right > fr.text.left && fr.text.bottom > fr.text.top,
                "стиль {style}: пустой текст"
            );
            assert!(inside(&fr.text, &fr.all) && inside(&fr.all, &whole), "стиль {style}: рамки");
            let px = fr.pixels();
            assert_eq!(px.len(), (fr.w * fr.h) as usize);
            assert!(px.iter().any(|p| p >> 24 == 255), "стиль {style}: нет ни одной плотной точки");
            for p in px {
                let a = p >> 24;
                assert!(
                    ((p >> 16) & 0xFF) <= a && ((p >> 8) & 0xFF) <= a && (p & 0xFF) <= a,
                    "стиль {style}: {p:08X}"
                );
            }
            // надпись не шире экрана
            assert!(fr.text.right - fr.text.left <= 1280, "стиль {style}");
        }
    }

    #[test]
    fn same_input_same_picture() {
        let (a, b) = (draw(&cfg(Style::Hero), (1280, 720)), draw(&cfg(Style::Hero), (1280, 720)));
        assert_eq!((a.w, a.h), (b.w, b.h));
        assert!(a.pixels() == b.pixels());
        // другое время — другая картинка
        let c = compose(
            &cfg(Style::Hero),
            &at("2026-03-07T10:15:00"),
            (1280, 720),
            &mut FontStore::default(),
        )
        .unwrap();
        assert!(a.pixels() != c.pixels());
    }

    // тень расширяет кадр за текст; без тени кадр — это сам текст
    #[test]
    fn shadow_extends_frame() {
        let with = draw(&cfg(Style::Hero), (1280, 720));
        let w = (with.all.right - with.all.left, with.text.right - with.text.left);
        assert!(w.0 > w.1, "с тенью кадр шире текста");
        let without = draw(
            &Config {
                shadow: false,
                ..cfg(Style::Hero)
            },
            (1280, 720),
        );
        let (a, t) = (without.all, without.text);
        assert_eq!((a.left, a.top, a.right, a.bottom), (t.left, t.top, t.right, t.bottom));
        // размер самого текста от тени не зависит
        assert_eq!(w.1, without.text.right - without.text.left);
    }

    // слишком широкая надпись уменьшается, чтобы влезть в 90% ширины экрана
    #[test]
    fn wide_text_is_shrunk() {
        let big = Config {
            scale: 300,
            ..cfg(Style::Hero)
        };
        let fr = draw(&big, (1280, 720));
        assert!(
            fr.text.right - fr.text.left <= 1280 * 9 / 10 + 8,
            "ширина {}",
            fr.text.right - fr.text.left
        );
        // а в обычном масштабе та же надпись заметно уже
        let normal = draw(&cfg(Style::Hero), (1280, 720));
        assert!(normal.text.right - normal.text.left < fr.text.right - fr.text.left);
    }

    #[test]
    fn text_color_is_used() {
        let fr = draw(
            &Config {
                color: 0xFF0000,
                shadow: false,
                ..cfg(Style::Minimal)
            },
            (1280, 720),
        );
        // без тени все точки — только красные (зелёного и синего нет)
        assert!(fr.pixels().iter().all(|p| p & 0xFFFF == 0));
        assert!(fr.pixels().contains(&0xFFFF_0000));
    }

    #[test]
    fn weather_widget_composes() {
        use crate::weather::{Day, Weather};
        let w = Weather {
            temp: -3.4,
            feels: -7.2,
            humidity: 81.0,
            wind: 4.1,
            code: 3,
            is_day: true,
            days: (0..4)
                .map(|i| Day {
                    dow: (5 + i) % 7,
                    tmax: 1.0,
                    tmin: -5.0,
                })
                .collect(),
            fetched: (14, 30),
        };
        let c = Config {
            weather_city: "Берлин, Германия".into(),
            weather_scale: 100,
            ..cfg(Style::Hero)
        };
        let fr = compose_weather(&c, &at("2026-03-07T09:41:05"), (1280, 720), &mut FontStore::default(), &w).expect("погода рисуется");
        assert!(fr.text.right > fr.text.left && inside(&fr.text, &fr.all));
        // крупнее масштаб — крупнее виджет
        let big = Config { weather_scale: 200, ..c };
        let fr2 = compose_weather(&big, &at("2026-03-07T09:41:05"), (1280, 720), &mut FontStore::default(), &w).unwrap();
        assert!(fr2.text.bottom - fr2.text.top > fr.text.bottom - fr.text.top);
    }

    #[test]
    fn test_frame_holds_pixels() {
        let z = RECT {
            left: 0,
            top: 0,
            right: 3,
            bottom: 2,
        };
        let fr = test_frame(3, 2, z, z, |x, y| (y * 10 + x) as u32);
        assert_eq!(fr.pixels(), [0, 1, 2, 10, 11, 12]);
    }
}
