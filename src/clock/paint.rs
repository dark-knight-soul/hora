// Окно часов: что оно показывает и как рисует себя (фон из файла обоев + часы и погода поверх).
use super::anim::{anim_tick, ANIM_TIMER};
use std::ffi::c_void;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// Данные для отрисовки каждого окна часов (отдельно от остального состояния: WM_PAINT может прийти в любой момент)
pub(super) struct PaintData {
    pub(super) hwnd: HWND,
    pub(super) bg_file: std::path::PathBuf, // фон этого монитора (cache\bg-N.raw)
    pub(super) clock: Vec<u32>,             // премультиплицированные пиксели часов
    pub(super) rect: RECT,                  // где часы лежат внутри окна
    pub(super) wx: Vec<u32>,                // пиксели виджета погоды
    pub(super) wrect: RECT,                 // где лежит виджет погоды
    pub(super) opacity: u32,
}

thread_local! {
    pub(super) static PAINT: std::cell::RefCell<Vec<PaintData>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Рисует кусок окна: фон из файла обоев + часы поверх. Память нужна только под этот кусок.
// SAFETY: вызывать из оконной процедуры при WM_PAINT: hwnd — наше окно, hdc — его контекст от BeginPaint.
// Память точек bits принадлежит картинке bmp (w×h по 4 байта); срез px живёт только до её удаления
// в конце функции, других ссылок на эту память нет.
unsafe fn paint_region(hwnd: HWND, hdc: HDC, r: RECT) {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let mdc = CreateCompatibleDC(hdc);
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = w;
    bi.bmiHeader.biHeight = -h;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut bits: *mut c_void = std::ptr::null_mut();
    let bmp = CreateDIBSection(mdc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
    if bmp.is_null() || bits.is_null() {
        DeleteObject(bmp as _); // пустую картинку система просто не примет
        DeleteDC(mdc);
        return;
    }
    let old = SelectObject(mdc, bmp as _);
    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (w * h) as usize);
    PAINT.with(|all| {
        let all = all.borrow();
        let Some(p) = all.iter().find(|p| p.hwnd == hwnd) else {
            px.fill(0);
            return;
        };
        if !crate::bg::read_rect(&p.bg_file, r.left, r.top, w, h, px) {
            px.fill(0);
        }
        // накладываем слои: часы и виджет погоды
        for (layer, c) in [(&p.clock, p.rect), (&p.wx, p.wrect)] {
            blend_layer(px, r, layer, c, p.opacity);
        }
    });
    BitBlt(hdc, r.left, r.top, w, h, mdc, 0, 0, SRCCOPY);
    SelectObject(mdc, old);
    DeleteObject(bmp as _);
    DeleteDC(mdc);
}

/// Кладёт слой поверх куска окна. `px` — точки куска `r` (0x00RRGGBB, координаты окна); `layer` — точки слоя
/// (цвет уже умножен на прозрачность), лежащего в прямоугольнике `c`; `opacity` — общая непрозрачность
/// слоя в процентах (меньше 10 и больше 100 не бывает).
fn blend_layer(px: &mut [u32], r: RECT, layer: &[u32], c: RECT, opacity: u32) {
    let (w, cw) = (r.right - r.left, c.right - c.left);
    if cw <= 0 || layer.is_empty() {
        return;
    }
    let op = opacity.clamp(10, 100);
    let x0 = r.left.max(c.left);
    let x1 = r.right.min(c.right);
    let y0 = r.top.max(c.top);
    let y1 = r.bottom.min(c.bottom);
    for y in y0..y1 {
        for x in x0..x1 {
            let s = layer[((y - c.top) * cw + (x - c.left)) as usize];
            let a = (s >> 24) * op / 100;
            if a == 0 {
                continue;
            }
            let d = &mut px[((y - r.top) * w + (x - r.left)) as usize];
            let mix = |sh: u32| -> u32 {
                let sc = ((s >> sh) & 0xFF) * op / 100;
                let dc = (*d >> sh) & 0xFF;
                (sc + dc * (255 - a) / 255).min(255)
            };
            *d = (mix(16) << 16) | (mix(8) << 8) | mix(0);
        }
    }
}

/// Оконная процедура окон часов и накладок анимации.
// SAFETY: вызывает только система — для окон класса WallClockFace, в потоке, который их создал
// (там же живут PAINT и ANIMS). ps — локальная структура; BeginPaint и EndPaint идут парой.
pub(super) unsafe extern "system" fn face_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => 1,
        WM_TIMER if wp == ANIM_TIMER => {
            anim_tick(hwnd);
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint_region(hwnd, hdc, ps.rcPaint);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    /// Одна точка слоя поверх одной точки фона.
    fn one(bg: u32, layer: u32, opacity: u32) -> u32 {
        let mut px = [bg];
        blend_layer(&mut px, rect(0, 0, 1, 1), &[layer], rect(0, 0, 1, 1), opacity);
        px[0]
    }

    #[test]
    fn blend_one_pixel() {
        // плотная точка слоя закрывает фон, прозрачная — не трогает
        assert_eq!(one(0x123456, 0xFFAA_BBCC, 100), 0xAABBCC);
        assert_eq!(one(0x123456, 0x0000_0000, 100), 0x123456);
        // наполовину прозрачный белый (цвет уже умножен на прозрачность) поверх чёрного и белого
        assert_eq!(one(0x000000, 0x8080_8080, 100), 0x808080);
        assert_eq!(one(0xFFFFFF, 0x8080_8080, 100), 0xFFFFFF);
        // чёрная тень плотностью 128 делит фон примерно пополам
        assert_eq!(one(0xC86432, 0x8000_0000, 100), 0x633118);
    }

    #[test]
    fn blend_with_opacity() {
        // непрозрачность 50%: плотная белая точка поверх чёрного — серый 127
        assert_eq!(one(0x000000, 0xFFFF_FFFF, 50), 0x7F7F7F);
        // а поверх белого — остаётся белой
        assert_eq!(one(0xFFFFFF, 0xFFFF_FFFF, 50), 0xFFFFFF);
        // меньше 10% и больше 100% не бывает
        assert_eq!(one(0x000000, 0xFFFF_FFFF, 0), one(0x000000, 0xFFFF_FFFF, 10));
        assert_eq!(one(0x000000, 0xFFFF_FFFF, 10), 0x191919);
        assert_eq!(one(0x000000, 0xFFFF_FFFF, 500), 0xFFFFFF);
        // почти невидимая точка при малой непрозрачности пропускается целиком
        assert_eq!(one(0x123456, 0x0505_0505, 10), 0x123456);
    }

    // слой кладётся только туда, где он пересекается с перерисовываемым куском окна
    #[test]
    fn blend_only_overlap() {
        let r = rect(10, 20, 14, 23); // кусок окна 4×3
        let c = rect(12, 21, 17, 26); // слой 5×5 — задевает правый нижний угол куска
        let layer: Vec<u32> = (0..25).map(|i| 0xFF00_0000 | (i + 1)).collect();
        let mut px = vec![0x111111u32; 12];
        blend_layer(&mut px, r, &layer, c, 100);
        #[rustfmt::skip]
        assert_eq!(px, [
            0x111111, 0x111111, 0x111111, 0x111111,
            0x111111, 0x111111, 1, 2,
            0x111111, 0x111111, 6, 7,
        ]);
    }

    #[test]
    fn blend_skips_empty_and_distant() {
        let mut px = vec![0x111111u32; 12];
        let before = px.clone();
        // слоя нет (часы выключены) — пустой список точек и пустой прямоугольник
        blend_layer(&mut px, rect(0, 0, 4, 3), &[], rect(0, 0, 0, 0), 100);
        blend_layer(&mut px, rect(0, 0, 4, 3), &[], rect(0, 0, 4, 3), 100);
        // слой в стороне от куска
        blend_layer(&mut px, rect(0, 0, 4, 3), &[0xFFFF_FFFF; 4], rect(100, 100, 102, 102), 100);
        blend_layer(&mut px, rect(0, 0, 4, 3), &[0xFFFF_FFFF; 4], rect(-2, -2, 0, 0), 100);
        assert_eq!(px, before);
    }

    // сумма цвета и остатка фона не переполняет канал даже на «неправильных» точках слоя
    #[test]
    fn blend_never_overflows_channel() {
        for layer in [0x10FF_FFFFu32, 0x01FF_00FF, 0x80FF_FFFF] {
            let out = one(0xFFFFFF, layer, 100);
            assert_eq!(out >> 24, 0);
            assert_eq!(out, 0xFFFFFF & out);
        }
        assert_eq!(one(0xFFFFFF, 0x10FF_FFFF, 100), 0xFFFFFF);
    }
}
