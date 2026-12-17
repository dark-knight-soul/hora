// Шрифты часов: встроенные файлы (лицензия OFL, см. assets/fonts), создание шрифта и замер строки.
use super::styles::Line;
use crate::util::{log, wide};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::*;

// Встроенные шрифты: (имя семейства, файл). В память грузится только тот, что реально выбран.
pub const EMBEDDED: [(&str, &[u8]); 15] = [
    // свой шрифт программы (tools/make_font.py): буквы с разрывами, латиница и кириллица
    ("WallClock Split", include_bytes!("../../assets/fonts/WallClockSplit.ttf")),
    ("Megrim", include_bytes!("../../assets/fonts/Megrim.ttf")),
    ("Michroma", include_bytes!("../../assets/fonts/Michroma.ttf")),
    ("Unbounded", include_bytes!("../../assets/fonts/Unbounded.ttf")),
    ("Jura", include_bytes!("../../assets/fonts/Jura.ttf")),
    ("Russo One", include_bytes!("../../assets/fonts/RussoOne.ttf")),
    ("Oswald", include_bytes!("../../assets/fonts/Oswald.ttf")),
    ("Comfortaa", include_bytes!("../../assets/fonts/Comfortaa.ttf")),
    ("Tektur", include_bytes!("../../assets/fonts/Tektur.ttf")),
    ("Exo 2", include_bytes!("../../assets/fonts/Exo2.ttf")),
    (
        "Montserrat Alternates Light",
        include_bytes!("../../assets/fonts/MontserratAlternates.ttf"),
    ),
    ("Cormorant Garamond", include_bytes!("../../assets/fonts/CormorantGaramond.ttf")),
    ("Press Start 2P", include_bytes!("../../assets/fonts/PressStart2P.ttf")),
    ("Hora Pixel", include_bytes!("../../assets/fonts/HoraPixel.ttf")),
    ("Hora Block", include_bytes!("../../assets/fonts/HoraBlock.ttf")),
];

#[derive(Default)]
pub struct FontStore {
    loaded: Vec<&'static str>,
}

thread_local! {
    // какие встроенные шрифты уже загружены (общий список для часов и окна настроек)
    static LOADED_FONTS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl FontStore {
    /// Подгружает встроенный шрифт в память только когда он реально нужен.
    pub fn ensure(&mut self, face: &str) {
        for (name, data) in EMBEDDED {
            if !name.eq_ignore_ascii_case(face) {
                continue;
            }
            let fresh = LOADED_FONTS.with(|l| {
                let mut l = l.borrow_mut();
                if l.contains(&name) {
                    false
                } else {
                    l.push(name);
                    true
                }
            });
            if fresh {
                // сюда система записывает, сколько шрифтов в файле (нам не нужно, но указатель обязателен)
                let mut n: u32 = 0;
                // SAFETY: data — встроенный в программу файл шрифта (живёт всё время работы), длина — его же;
                // n — живая локальная переменная, система пишет в неё только во время вызова
                let h = unsafe { AddFontMemResourceEx(data.as_ptr() as *const c_void, data.len() as u32, std::ptr::null(), &raw mut n) };
                if h.is_null() {
                    log(&format!("не удалось загрузить шрифт {name}"));
                }
            }
            if !self.loaded.contains(&name) {
                self.loaded.push(name);
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct FontSpec {
    pub(super) face: String,
    pub(super) px: i32,
    pub(super) weight: i32,
    pub(super) stretch: f32, // 1.0 — обычная ширина букв, больше — шире
}

/// Замер строки. Шрифт `font` создан для неё; удалить его должен тот, кто получил замер.
pub(super) struct Measured {
    pub(super) font: HFONT,
    pub(super) width: i32,
    pub(super) ascent: i32,
    pub(super) height: i32,
    pub(super) cap: i32,
}

fn create_font(f: &FontSpec, width: i32) -> HFONT {
    let face = wide(&f.face);
    // SAFETY: face — строка UTF-16 с нулём в конце, живёт до конца функции; остальные параметры — числа
    unsafe {
        CreateFontW(
            -f.px,
            width,
            0,
            0,
            f.weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_TT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            NONANTIALIASED_QUALITY as _,
            (DEFAULT_PITCH | FF_DONTCARE) as _,
            face.as_ptr(),
        )
    }
}

pub(super) fn measure(dc: HDC, l: &Line) -> Measured {
    // SAFETY: dc — живой контекст в памяти от вызывающего (compose_with). Все структуры, куда пишет система,
    // — локальные переменные верного типа и размера. Текст — живой срез, длина — его же (при длине 0 система
    // указатель не читает). Буфер под OUTLINETEXTMETRICW выделен из u64 (выравнивание 8 — не меньше нужного)
    // и не короче need байт, поэтому читать из него поле otmsCapEmHeight можно. Прежний шрифт в контекст
    // возвращаем; созданный шрифт отдаём в Measured (удалит получатель).
    unsafe {
        let mut font = create_font(&l.font, 0);
        let mut old = SelectObject(dc, font as _);
        // растянутый по ширине шрифт: берём обычную среднюю ширину буквы и умножаем
        if (l.font.stretch - 1.0).abs() > 0.01 {
            let mut tm0: TEXTMETRICW = std::mem::zeroed();
            GetTextMetricsW(dc, &mut tm0);
            SelectObject(dc, old);
            DeleteObject(font as _);
            font = create_font(&l.font, ((tm0.tmAveCharWidth as f32) * l.font.stretch).round().max(1.0) as i32);
            old = SelectObject(dc, font as _);
        }
        SetTextCharacterExtra(dc, l.spacing);
        let mut sz = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, l.text.as_ptr(), l.text.len() as i32, &mut sz);
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(dc, &mut tm);
        // Высота заглавных: меряем реальный контур буквы «H» — метаданным некоторых шрифтов верить нельзя
        let mut cap = 0i32;
        let mut gm: GLYPHMETRICS = std::mem::zeroed();
        let one = FIXED { fract: 0, value: 1 };
        let zero = FIXED { fract: 0, value: 0 };
        let mat = MAT2 {
            eM11: one,
            eM12: zero,
            eM21: zero,
            eM22: one,
        };
        if GetGlyphOutlineW(dc, 'H' as u32, GGO_METRICS, &mut gm, 0, std::ptr::null_mut(), &mat) != GDI_ERROR as u32 {
            cap = gm.gmptGlyphOrigin.y;
        }
        let need = if cap > 0 {
            0
        } else {
            GetOutlineTextMetricsW(dc, 0, std::ptr::null_mut())
        };
        if need > 0 {
            let mut buf = vec![0u64; (need as usize).div_ceil(8)];
            let otm = buf.as_mut_ptr() as *mut OUTLINETEXTMETRICW;
            if GetOutlineTextMetricsW(dc, need, otm) > 0 {
                cap = (*otm).otmsCapEmHeight as i32;
            }
        }
        if cap <= 0 {
            cap = tm.tmAscent * 7 / 10;
        }
        SelectObject(dc, old);
        Measured {
            font,
            width: (sz.cx - l.spacing).max(1),
            ascent: tm.tmAscent,
            height: tm.tmHeight,
            cap,
        }
    }
}
