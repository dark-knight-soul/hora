// «Кисть» одного кадра: скруглённые фигуры и картинки через GDI+, текст и области нажатия.
// Фигуры рисуются сразу, а текст и области нажатия копятся в списках: текст выводится в конце
// кадра обычным GDI (у него чёткий ClearType), области нажатия забирает окно.
use super::anim::ease_out;
use super::focus::Stop;
use super::{Fonts, Img, F};
use crate::gdip::{Gdip, G};
use windows_sys::Win32::Foundation::{RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;

/// Строка текста, отложенная до конца кадра.
pub(super) struct TextCmd {
    pub(super) r: RECT,
    pub(super) s: Vec<u16>,
    pub(super) f: F,
    pub(super) color: u32,
    pub(super) flags: u32,
}

/// Кисть для рисования одного кадра.
///
/// На что опираются блоки unsafe ниже: `g` — живой холст GDI+, а `hdc` — живой контекст GDI
/// на всё время жизни Ctx. Так и есть: paint создаёт холст перед Ctx, а удаляет после
/// последнего рисования. В тестах холста может не быть (null) — GDI+ на пустой указатель
/// отвечает ошибкой и ничего не делает.
pub(super) struct Ctx<'a> {
    pub(super) gp: &'static Gdip,
    pub(super) g: G,
    pub(super) hdc: HDC,
    pub(super) s: f32,
    pub(super) fonts: &'a Fonts,
    pub(super) hover: usize,
    pub(super) texts: Vec<TextCmd>,
    pub(super) hits: Vec<(RECT, usize)>,
    // Остановки фокуса клавиатуры: всё, что можно нажать, — в отличие от hits, вместе с тем, что
    // сейчас за краем окна (Tab должен уметь дойти и туда — окно само прокрутится).
    pub(super) stops: Vec<Stop>,
    group: (u32, bool),      // группа вариантов, которая сейчас рисуется: (номер, строгая сетка); 0 — нет
    groups: u32,             // сколько групп уже было в этом кадре
    pub(super) pinned: bool, // рисуем то, что не прокручивается (боковое меню)
    pub(super) view_h: f32,
    pub(super) dry: bool, // true — ничего не рисуем, только считаем размеры (для карточек)
    pub(super) slider_track: Option<(f32, f32)>,
    pub(super) hover_prev: usize,
    pub(super) hover_t: f32,
    pub(super) prev_t: f32,
    pub(super) switch_anim: Option<(usize, f32, bool)>,
    // Занятая память в десятых долях мегабайта. Замеряется один раз на кадр: цифра стоит в двух
    // местах (боковое меню и «О программе») и должна быть одной и той же.
    pub(super) mem: u32,
    pub(super) mem_pill: Option<RECT>, // где цифра памяти нарисована в боковом меню
    pub(super) mem_line: Option<RECT>, // и в карточке «О программе» (если она в кадре)
    // строка «Следующие обои через N мин», если она в кадре: показанное число минут и её место
    pub(super) next_min: Option<(u64, RECT)>,
}

impl<'a> Ctx<'a> {
    /// Кисть нового кадра высотой view_h: списки текста и областей нажатия пусты, ничего не наведено
    /// и ничего не движется (подсветку и анимации окно выставляет следом из своего состояния).
    pub(super) fn new(gp: &'static Gdip, g: G, hdc: HDC, s: f32, fonts: &'a Fonts, view_h: f32) -> Ctx<'a> {
        Ctx {
            gp,
            g,
            hdc,
            s,
            fonts,
            hover: 0,
            texts: Vec::new(),
            hits: Vec::new(),
            stops: Vec::new(),
            group: (0, false),
            groups: 0,
            pinned: false,
            view_h,
            dry: false,
            slider_track: None,
            hover_prev: 0,
            hover_t: 0.0,
            prev_t: 0.0,
            switch_anim: None,
            mem: 0,
            mem_pill: None,
            mem_line: None,
            next_min: None,
        }
    }
}

impl Ctx<'_> {
    /// Насколько элемент сейчас подсвечен (0..1): наведённый плавно «загорается», прежний — гаснет.
    pub(super) fn hv(&self, id: usize) -> f32 {
        if id == 0 {
            0.0
        } else if id == self.hover {
            ease_out(self.hover_t)
        } else if id == self.hover_prev {
            ease_out(self.prev_t)
        } else {
            0.0
        }
    }
    pub(super) fn p(&self, v: f32) -> f32 {
        v * self.s
    }
    pub(super) fn visible(&self, y: f32, h: f32) -> bool {
        y + h >= 0.0 && y <= self.view_h
    }
    // SAFETY: контур создаётся здесь же; при неудаче остаётся null, а функции GDI+ пустой указатель
    // не трогают (возвращают ошибку). Вызывающий обязан удалить контур через del_path.
    unsafe fn rr_path(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> G {
        let mut path: G = std::ptr::null_mut();
        (self.gp.path)(0, &mut path);
        let d = (r * 2.0).min(w).min(h).max(0.1);
        (self.gp.arc)(path, x, y, d, d, 180.0, 90.0);
        (self.gp.arc)(path, x + w - d, y, d, d, 270.0, 90.0);
        (self.gp.arc)(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        (self.gp.arc)(path, x, y + h - d, d, d, 90.0, 90.0);
        (self.gp.close)(path);
        path
    }
    pub(super) fn fill_rr(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32) {
        if self.dry || !self.visible(y, h) {
            return;
        }
        // SAFETY: self.g — живой холст кадра (см. Ctx); контур и кисть создаются и удаляются здесь же по одному разу.
        unsafe {
            let path = self.rr_path(x, y, w, h, r);
            let mut b: G = std::ptr::null_mut();
            (self.gp.solid)(color, &mut b);
            (self.gp.fill_path)(self.g, b, path);
            (self.gp.del_brush)(b);
            (self.gp.del_path)(path);
        }
    }
    #[allow(clippy::too_many_arguments)] // место, скругление, цвет и толщина — естественный набор для рамки
    pub(super) fn stroke_rr(&self, x: f32, y: f32, w: f32, h: f32, r: f32, color: u32, width: f32) {
        if self.dry || !self.visible(y, h) {
            return;
        }
        // SAFETY: self.g — живой холст кадра (см. Ctx); контур и перо создаются и удаляются здесь же по одному разу.
        unsafe {
            let path = self.rr_path(x, y, w, h, r);
            let mut pen: G = std::ptr::null_mut();
            (self.gp.pen)(color, width, 2, &mut pen);
            (self.gp.draw_path)(self.g, pen, path);
            (self.gp.del_pen)(pen);
            (self.gp.del_path)(path);
        }
    }
    pub(super) fn circle(&self, cx: f32, cy: f32, r: f32, color: u32) {
        if self.dry {
            return;
        }
        // SAFETY: self.g — живой холст кадра (см. Ctx); контур и кисть создаются и удаляются здесь же по одному разу.
        unsafe {
            let mut path: G = std::ptr::null_mut();
            (self.gp.path)(0, &mut path);
            (self.gp.ellipse)(path, cx - r, cy - r, r * 2.0, r * 2.0);
            let mut b: G = std::ptr::null_mut();
            (self.gp.solid)(color, &mut b);
            (self.gp.fill_path)(self.g, b, path);
            (self.gp.del_brush)(b);
            (self.gp.del_path)(path);
        }
    }
    /// Левая половина круга (для образца цвета «авто»).
    pub(super) fn half_left(&self, cx: f32, cy: f32, r: f32, color: u32) {
        if self.dry {
            return;
        }
        // SAFETY: self.g — живой холст кадра (см. Ctx); контур и кисть создаются и удаляются здесь же по одному разу.
        unsafe {
            let mut path: G = std::ptr::null_mut();
            (self.gp.path)(0, &mut path);
            (self.gp.arc)(path, cx - r, cy - r, r * 2.0, r * 2.0, 90.0, 180.0);
            (self.gp.close)(path);
            let mut b: G = std::ptr::null_mut();
            (self.gp.solid)(color, &mut b);
            (self.gp.fill_path)(self.g, b, path);
            (self.gp.del_brush)(b);
            (self.gp.del_path)(path);
        }
    }
    pub(super) fn ring(&self, cx: f32, cy: f32, r: f32, color: u32, width: f32) {
        if self.dry {
            return;
        }
        // SAFETY: self.g — живой холст кадра (см. Ctx); контур и перо создаются и удаляются здесь же по одному разу.
        unsafe {
            let mut path: G = std::ptr::null_mut();
            (self.gp.path)(0, &mut path);
            (self.gp.ellipse)(path, cx - r, cy - r, r * 2.0, r * 2.0);
            let mut pen: G = std::ptr::null_mut();
            (self.gp.pen)(color, width, 2, &mut pen);
            (self.gp.draw_path)(self.g, pen, path);
            (self.gp.del_pen)(pen);
            (self.gp.del_path)(path);
        }
    }
    /// Картинка со скруглёнными углами.
    pub(super) fn image(&self, img: &Img, x: f32, y: f32, w: f32, h: f32, r: f32) {
        if self.dry || !self.visible(y, h) || img.px.is_empty() {
            return;
        }
        // GDI+ читает w×h точек прямо из img.px — картинку, которой точек не хватает, не рисуем
        if img.w <= 0 || img.h <= 0 || img.px.len() < img.w as usize * img.h as usize {
            return;
        }
        // SAFETY: картинка GDI+ строится поверх точек img.px без копирования: их там не меньше w*h по 4 байта
        // (проверено выше), а img живёт дольше bmp — тот удаляется в конце этого же блока. GDI+ из буфера
        // только читает, поэтому приведение к *mut безвредно. self.g — живой холст кадра (см. Ctx).
        unsafe {
            let mut bmp: G = std::ptr::null_mut();
            (self.gp.bitmap)(img.w, img.h, img.w * 4, 0x0002_2009, img.px.as_ptr() as *mut u8, &mut bmp);
            if bmp.is_null() {
                return;
            }
            let (x, y) = (x.round(), y.round());
            let exact = (w - img.w as f32).abs() < 1.5 && (h - img.h as f32).abs() < 1.5;
            let (w, h) = if exact { (img.w as f32, img.h as f32) } else { (w, h) };
            let path = self.rr_path(x, y, w, h, r);
            (self.gp.clip_path)(self.g, path, 0);
            if exact {
                // размер уже точный: переносим точки как есть — в разы быстрее бикубического сглаживания
                (self.gp.interp)(self.g, 5);
                (self.gp.draw_image)(self.g, bmp, x, y, w, h);
                (self.gp.interp)(self.g, 7);
            } else {
                (self.gp.draw_image)(self.g, bmp, x, y, w, h);
            }
            (self.gp.reset_clip)(self.g);
            (self.gp.del_path)(path);
            (self.gp.del_image)(bmp);
        }
    }
    #[allow(clippy::too_many_arguments)] // место, строка, шрифт, цвет и выравнивание — как у DrawTextW
    pub(super) fn text(&mut self, x: f32, y: f32, w: f32, h: f32, s: &str, f: F, color: u32, flags: u32) {
        // пустую строку не рисуем: DrawTextW с длиной 0 всё равно читает первый символ, а у пустого
        // Vec указатель «заглушка» (0x2) — падение в USER32 (так было в разделе «Погода» без данных)
        if s.is_empty() || self.dry || !self.visible(y, h) {
            return;
        }
        let r = RECT {
            left: x as i32,
            top: y as i32,
            right: (x + w) as i32,
            bottom: (y + h) as i32,
        };
        self.texts.push(TextCmd {
            r,
            s: s.encode_utf16().collect(),
            f,
            color,
            flags,
        });
    }
    pub(super) fn text_w(&self, s: &str, f: F) -> f32 {
        self.text_size(s, f).0
    }
    /// Высота текста шрифтом f, если переносить его по словам в колонке шириной w.
    pub(super) fn wrapped_h(&self, s: &str, f: F, w: f32) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        // SAFETY: self.hdc — контекст кадра (см. Ctx); с DT_CALCRECT DrawTextW ничего не рисует, а только
        // пишет размер в r; строка жива до конца вызова, её длина передана явно; прежний шрифт возвращаем.
        unsafe {
            let old = SelectObject(self.hdc, self.fonts.get(f) as _);
            let text: Vec<u16> = s.encode_utf16().collect();
            let mut r = RECT {
                left: 0,
                top: 0,
                right: w.max(1.0) as i32,
                bottom: 0,
            };
            DrawTextW(
                self.hdc,
                text.as_ptr(),
                text.len() as i32,
                &mut r,
                DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX,
            );
            SelectObject(self.hdc, old);
            r.bottom as f32
        }
    }
    /// Прямоугольник в целых точках окна (для областей перерисовки).
    pub(super) fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> RECT {
        RECT {
            left: x.floor() as i32,
            top: y.floor() as i32,
            right: (x + w).ceil() as i32,
            bottom: (y + h).ceil() as i32,
        }
    }
    /// Ширина и высота строки шрифтом f, в точках окна.
    pub(super) fn text_size(&self, s: &str, f: F) -> (f32, f32) {
        if s.is_empty() {
            return (0.0, 0.0);
        }
        // SAFETY: self.hdc — контекст кадра (см. Ctx); строка w жива до конца вызова, её длина передана явно;
        // прежний шрифт возвращаем в контекст.
        unsafe {
            let old = SelectObject(self.hdc, self.fonts.get(f) as _);
            let w: Vec<u16> = s.encode_utf16().collect();
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(self.hdc, w.as_ptr(), w.len() as i32, &mut sz);
            SelectObject(self.hdc, old);
            (sz.cx as f32, sz.cy as f32)
        }
    }
    /// Область нажатия элемента id. Форма для рамки фокуса — «таблетка».
    pub(super) fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, id: usize) {
        self.hit_as(x, y, w, h, id, -1.0, false);
    }
    /// Область нажатия с подробностями для клавиатуры: rad — скругление углов элемента (меньше
    /// нуля — «таблетка»), on — это выбранный вариант своей группы.
    #[allow(clippy::too_many_arguments)] // место, номер и два свойства для клавиатуры
    pub(super) fn hit_as(&mut self, x: f32, y: f32, w: f32, h: f32, id: usize, rad: f32, on: bool) {
        if self.dry {
            return;
        }
        let r = RECT {
            left: x as i32,
            top: y as i32,
            right: (x + w) as i32,
            bottom: (y + h) as i32,
        };
        // мышью нажимается только то, что видно; клавиатуре нужен весь раздел
        if self.visible(y, h) {
            self.hits.push((r, id));
        }
        self.stop(r, id, rad, on);
    }
    /// Место для фокуса клавиатуры без области нажатия (поле города: мышь в нём ловит сама Windows).
    pub(super) fn focus_only(&mut self, x: f32, y: f32, w: f32, h: f32, id: usize) {
        if !self.dry {
            let r = RECT {
                left: x as i32,
                top: y as i32,
                right: (x + w) as i32,
                bottom: (y + h) as i32,
            };
            self.stop(r, id, -1.0, false);
        }
    }
    fn stop(&mut self, r: RECT, id: usize, rad: f32, on: bool) {
        self.stops.push(Stop {
            r,
            id,
            group: self.group.0,
            grid: self.group.1,
            on,
            pinned: self.pinned,
            rad,
        });
    }
    /// Дальше рисуется группа вариантов (ряд «таблеток», сетка, список): для Tab это одна остановка,
    /// внутри ходят стрелки. grid — строгая сетка: стрелка у края ряда на следующий ряд не переходит.
    pub(super) fn group_begin(&mut self, grid: bool) {
        if !self.dry {
            self.groups += 1;
            self.group = (self.groups, grid);
        }
    }
    pub(super) fn group_end(&mut self) {
        self.group = (0, false);
    }
}

/// Выводит накопленный за кадр текст обычным GDI (ClearType) — когда фигуры GDI+ уже готовы.
// SAFETY: mdc — живой контекст кадра (тот же, что в c.hdc); каждая строка живёт в c.texts до конца
// вызова, её длина передаётся явно, а пустые строки пропускаются (у пустого Vec указатель — заглушка).
pub(super) unsafe fn flush_texts(c: &mut Ctx, mdc: HDC) {
    SetBkMode(mdc, TRANSPARENT as _);
    for t in &mut c.texts {
        SelectObject(mdc, c.fonts.get(t.f) as _);
        SetTextColor(mdc, t.color);
        if !t.s.is_empty() {
            DrawTextW(mdc, t.s.as_mut_ptr(), t.s.len() as i32, &mut t.r, t.flags | DT_NOPREFIX);
        }
    }
}

/// Холст в памяти для тестов рисования: картинка w×h и холст GDI+ поверх неё. Окно не создаётся.
#[cfg(test)]
pub(super) mod testkit {
    use super::super::Fonts;
    use super::Ctx;
    use crate::gdip::{self, G};
    use std::ffi::c_void;
    use windows_sys::Win32::Graphics::Gdi::*;

    pub struct Canvas {
        pub dc: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bits: *mut u32,
        g: G,
        pub w: i32,
        pub h: i32,
        pub s: f32, // масштаб, которым рисует кисть этого холста
        fonts: Fonts,
    }

    impl Canvas {
        /// Холст при масштабе 100 %.
        pub fn new(w: i32, h: i32) -> Canvas {
            Canvas::scaled(w, h, 1.0)
        }

        /// Холст для окна с масштабом s (масштаб экрана × увеличение ради крупного текста).
        pub fn scaled(w: i32, h: i32, s: f32) -> Canvas {
            let gp = gdip::get().expect("GDI+ должна загрузиться");
            // SAFETY: обычное создание контекста в памяти; BITMAPINFO — простая структура (нули корректны),
            // bits получает адрес точек, которыми владеет картинка bmp. Холст GDI+ привязан к контексту dc
            // и удаляется в Drop раньше него.
            unsafe {
                let dc = CreateCompatibleDC(std::ptr::null_mut());
                let mut bi: BITMAPINFO = std::mem::zeroed();
                bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bi.bmiHeader.biWidth = w;
                bi.bmiHeader.biHeight = -h;
                bi.bmiHeader.biPlanes = 1;
                bi.bmiHeader.biBitCount = 32;
                let mut bits: *mut c_void = std::ptr::null_mut();
                let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
                assert!(!bmp.is_null() && !bits.is_null(), "картинка в памяти не создалась");
                let old = SelectObject(dc, bmp as _);
                let mut g: G = std::ptr::null_mut();
                assert_eq!((gp.from_hdc)(dc, &mut g), 0);
                // те же настройки холста, что у настоящего кадра (см. paint_inner)
                (gp.smoothing)(g, 4);
                (gp.interp)(g, 7);
                Canvas {
                    dc,
                    bmp,
                    old,
                    bits: bits as *mut u32,
                    g,
                    w,
                    h,
                    s,
                    fonts: Fonts::new(s),
                }
            }
        }

        /// Кисть кадра поверх холста: ничего не наведено, ничего не движется.
        pub fn ctx(&self) -> Ctx<'_> {
            let mut c = Ctx::new(gdip::get().unwrap(), self.g, self.dc, self.s, &self.fonts, self.h as f32);
            c.mem = super::super::paint::memory_tenths();
            c
        }

        /// Все точки холста (0x00RRGGBB), строками сверху вниз.
        fn all(&self) -> Vec<u32> {
            // SAFETY: bits указывает на w*h точек картинки, которая жива, пока жив self;
            // GdiFlush дожидается конца рисования GDI.
            unsafe {
                GdiFlush();
                std::slice::from_raw_parts(self.bits, (self.w * self.h) as usize)
                    .iter()
                    .map(|p| p & 0x00FF_FFFF)
                    .collect()
            }
        }

        /// Весь холст разом (0x00RRGGBB, строками сверху вниз) — чтобы сравнивать кадры целиком.
        pub fn pixels(&self) -> Vec<u32> {
            self.all()
        }

        /// Цвет точки без старшего байта (0xRRGGBB).
        pub fn px(&self, x: i32, y: i32) -> u32 {
            assert!(x >= 0 && y >= 0 && x < self.w && y < self.h, "точка {x},{y} вне холста");
            self.all()[(y * self.w + x) as usize]
        }

        /// Сколько точек закрашено (не чёрные).
        pub fn painted(&self) -> usize {
            self.all().iter().filter(|&&p| p != 0).count()
        }

        /// Сколько точек закрашено вне прямоугольника (x0, y0)..(x1, y1); правый и нижний край не входят.
        pub fn painted_outside(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> usize {
            let all = self.all();
            let mut n = 0;
            for y in 0..self.h {
                for x in 0..self.w {
                    let inside = x >= x0 && x < x1 && y >= y0 && y < y1;
                    n += (!inside && all[(y * self.w + x) as usize] != 0) as usize;
                }
            }
            n
        }

        /// Снова чёрный холст.
        pub fn clear(&self) {
            // SAFETY: те же w*h точек, что в all(); других ссылок на них в этот момент нет.
            unsafe {
                GdiFlush();
                std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize).fill(0);
            }
        }
    }

    impl Drop for Canvas {
        fn drop(&mut self) {
            // SAFETY: удаляем холст GDI+, возвращаем в контекст прежнюю картинку и удаляем свои объекты —
            // каждый один раз и в порядке, обратном созданию.
            unsafe {
                (gdip::get().unwrap().del_graphics)(self.g);
                SelectObject(self.dc, self.old);
                DeleteObject(self.bmp as _);
                DeleteDC(self.dc);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::theme::{argb, rgb};
    use super::testkit::Canvas;
    use super::*;

    const RED: u32 = argb(255, 0, 0);

    #[test]
    fn fill_rr_paints_inside_only() {
        let cv = Canvas::new(60, 40);
        let c = cv.ctx();
        c.fill_rr(10.0, 10.0, 30.0, 20.0, 4.0, RED);
        assert_eq!(cv.px(25, 20), 0xFF0000, "середина залита");
        assert_eq!(cv.px(11, 20), 0xFF0000, "у левого края — тоже");
        assert_eq!(cv.px(5, 20), 0, "слева от фигуры пусто");
        assert_eq!(cv.px(45, 20), 0, "справа пусто");
        assert_ne!(cv.px(10, 10), 0xFF0000, "угол скруглён — в самой вершине заливки нет");
        assert_eq!(cv.painted_outside(9, 9, 41, 31), 0, "за пределы прямоугольника не вылезает");
    }

    #[test]
    fn stroke_rr_draws_the_border_and_leaves_the_middle() {
        let cv = Canvas::new(60, 40);
        let c = cv.ctx();
        c.stroke_rr(10.5, 10.5, 29.0, 19.0, 4.0, RED, 1.0);
        assert_eq!(cv.px(25, 20), 0, "середина не тронута");
        assert_ne!(cv.px(25, 10), 0, "верхняя сторона рамки");
        assert_ne!(cv.px(25, 29), 0, "нижняя сторона рамки");
        assert_ne!(cv.px(10, 20), 0, "левая сторона рамки");
    }

    #[test]
    fn circle_ring_and_half_circle() {
        let cv = Canvas::new(40, 40);
        let c = cv.ctx();
        c.circle(20.0, 20.0, 8.0, RED);
        assert_eq!(cv.px(20, 20), 0xFF0000);
        assert_eq!(cv.px(14, 20), 0xFF0000);
        assert_eq!(cv.px(35, 20), 0);
        assert_eq!(cv.px(27, 27), 0, "угол описанного квадрата пуст — это круг");

        cv.clear();
        c.ring(20.0, 20.0, 8.0, RED, 2.0);
        assert_eq!(cv.px(20, 20), 0, "у кольца середина пустая");
        assert_ne!(cv.px(27, 20), 0, "обводка на расстоянии радиуса");
        assert_ne!(cv.px(20, 12), 0);

        cv.clear();
        c.half_left(20.0, 20.0, 8.0, RED);
        assert_eq!(cv.px(15, 20), 0xFF0000, "левая половина залита");
        assert_eq!(cv.px(25, 20), 0, "правая — нет");
    }

    #[test]
    fn dry_run_draws_and_records_nothing() {
        let cv = Canvas::new(60, 60);
        let mut c = cv.ctx();
        c.dry = true;
        let img = Img {
            w: 4,
            h: 4,
            px: vec![0xFFFF_FFFF; 16],
        };
        c.fill_rr(5.0, 5.0, 30.0, 30.0, 4.0, RED);
        c.stroke_rr(5.0, 5.0, 30.0, 30.0, 4.0, RED, 2.0);
        c.circle(20.0, 20.0, 8.0, RED);
        c.half_left(20.0, 20.0, 8.0, RED);
        c.ring(20.0, 20.0, 8.0, RED, 2.0);
        c.image(&img, 5.0, 5.0, 4.0, 4.0, 0.0);
        c.icon(super::super::icons::Ic::Clock, 5.0, 5.0, 24.0, RED, 0);
        c.logo(5.0, 5.0, 32.0);
        c.text(5.0, 5.0, 50.0, 20.0, "Hora", F::Body, rgb(255, 255, 255), DT_LEFT);
        c.hit(5.0, 5.0, 30.0, 30.0, 7);
        assert_eq!(cv.painted(), 0, "сухой прогон ничего не рисует");
        assert!(c.texts.is_empty() && c.hits.is_empty(), "и ничего не запоминает");
    }

    #[test]
    fn what_is_scrolled_out_of_view_is_skipped() {
        let cv = Canvas::new(60, 40);
        let mut c = cv.ctx();
        // видно всё, что хоть краем касается окна высотой 40
        assert!(c.visible(-10.0, 10.0));
        assert!(!c.visible(-10.5, 10.0));
        assert!(c.visible(40.0, 5.0));
        assert!(!c.visible(40.5, 5.0));
        c.fill_rr(5.0, 50.0, 30.0, 20.0, 4.0, RED);
        c.fill_rr(5.0, -30.0, 30.0, 20.0, 4.0, RED);
        c.text(5.0, 50.0, 50.0, 20.0, "Hora", F::Body, 0, DT_LEFT);
        c.hit(5.0, 50.0, 30.0, 20.0, 7);
        c.hit(5.0, -30.0, 30.0, 20.0, 8);
        assert_eq!(cv.painted(), 0);
        assert!(c.texts.is_empty() && c.hits.is_empty(), "по невидимому нажать нельзя");
    }

    #[test]
    fn hit_records_the_area_in_whole_pixels() {
        let cv = Canvas::new(60, 60);
        let mut c = cv.ctx();
        c.hit(10.7, 20.2, 30.0, 10.0, 7);
        c.hit(0.0, 0.0, 5.0, 5.0, 9);
        assert_eq!(c.hits.len(), 2);
        let (r, id) = c.hits[0];
        assert_eq!((r.left, r.top, r.right, r.bottom, id), (10, 20, 40, 30, 7));
        assert_eq!(c.hits[1].1, 9, "области идут в порядке рисования");
    }

    #[test]
    fn empty_text_is_never_queued() {
        let cv = Canvas::new(200, 60);
        let mut c = cv.ctx();
        c.text(5.0, 5.0, 100.0, 20.0, "", F::Body, 0, DT_LEFT);
        assert!(
            c.texts.is_empty(),
            "пустую строку в очередь не кладём (иначе DrawTextW читает мимо)"
        );
        c.text(5.9, 5.9, 100.0, 20.0, "Hora", F::Body, 0x112233, DT_LEFT);
        assert_eq!(c.texts.len(), 1);
        let t = &c.texts[0];
        assert_eq!((t.r.left, t.r.top, t.r.right, t.r.bottom), (5, 5, 105, 25));
        assert_eq!(String::from_utf16_lossy(&t.s), "Hora");
        assert_eq!((t.color, t.flags), (0x112233, DT_LEFT));
    }

    #[test]
    fn text_width_grows_with_the_string_and_the_font() {
        let cv = Canvas::new(10, 10);
        let c = cv.ctx();
        assert_eq!(c.text_w("", F::Body), 0.0);
        let one = c.text_w("W", F::Body);
        assert!(one > 0.0);
        assert!(c.text_w("WW", F::Body) > one);
        assert!(c.text_w("W", F::Title) > one, "заголовок крупнее обычного текста");
        assert!(c.text_w("W", F::Small) < one, "мелкий — мельче");
    }

    #[test]
    fn queued_text_is_drawn_by_flush() {
        let cv = Canvas::new(200, 60);
        let mut c = cv.ctx();
        c.text(
            10.0,
            10.0,
            180.0,
            40.0,
            "Hora",
            F::Title,
            rgb(255, 255, 255),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        assert_eq!(cv.painted(), 0, "до конца кадра текст только в очереди");
        // SAFETY: cv.dc — живой контекст холста, тот же, что в c.hdc.
        unsafe { flush_texts(&mut c, cv.dc) };
        assert!(cv.painted() > 20, "буквы появились");
        assert_eq!(cv.painted_outside(10, 10, 190, 50), 0, "текст не вышел за свою рамку");
    }

    #[test]
    fn hover_strength_follows_the_animation() {
        let cv = Canvas::new(10, 10);
        let mut c = cv.ctx();
        (c.hover, c.hover_t, c.hover_prev, c.prev_t) = (5, 1.0, 3, 0.5);
        assert_eq!(c.hv(5), 1.0, "наведённый горит полностью");
        assert_eq!(c.hv(3), ease_out(0.5), "прежний — гаснет");
        assert_eq!(c.hv(9), 0.0);
        assert_eq!(c.hv(0), 0.0);
        // 0 — «ничего не наведено»: даже если так записано в состоянии, подсветки нет
        (c.hover, c.hover_prev) = (0, 0);
        assert_eq!(c.hv(0), 0.0);
        assert_eq!(c.p(10.0), 10.0);
        c.s = 1.5;
        assert_eq!(c.p(10.0), 15.0, "размеры макета умножаются на масштаб");
    }

    #[test]
    fn image_is_copied_as_is_when_the_size_matches() {
        let cv = Canvas::new(24, 24);
        let c = cv.ctx();
        let mut img = Img {
            w: 8,
            h: 8,
            px: vec![0xFF33_6699; 64],
        };
        img.px[3 * 8 + 2] = 0xFFFF_FFFF; // одна белая точка: столбец 2, строка 3
        c.image(&img, 4.0, 6.0, 8.0, 8.0, 0.0);
        assert_eq!(cv.px(6, 8), 0x336699);
        assert_eq!(cv.px(4 + 2, 6 + 3), 0xFFFFFF, "точка легла ровно на своё место");
        assert_eq!(cv.px(4 + 3, 6 + 3), 0x336699, "и не размазалась на соседей");
        assert_eq!(cv.painted_outside(4, 6, 12, 14), 0);
    }

    #[test]
    fn image_is_stretched_and_clipped_by_round_corners() {
        let cv = Canvas::new(48, 48);
        let c = cv.ctx();
        let img = Img {
            w: 16,
            h: 16,
            px: vec![0xFF33_6699; 256],
        };
        c.image(&img, 8.0, 8.0, 32.0, 32.0, 10.0);
        let mid = cv.px(24, 24);
        for sh in [16, 8, 0] {
            assert!(
                ((mid >> sh) & 0xFF).abs_diff((0x336699 >> sh) & 0xFF) <= 3,
                "середина — цвет картинки, а не {mid:06X}"
            );
        }
        assert_eq!(cv.px(8, 8), 0, "скруглённый угол обрезан");
        assert_eq!(cv.painted_outside(8, 8, 40, 40), 0);
        // после картинки ограничение снято: следующая фигура рисуется где угодно
        c.fill_rr(0.0, 0.0, 4.0, 4.0, 0.0, RED);
        assert_eq!(cv.px(1, 1), 0xFF0000);
    }

    #[test]
    fn broken_image_is_not_drawn() {
        let cv = Canvas::new(24, 24);
        let c = cv.ctx();
        // точек меньше, чем обещают размеры: GDI+ читала бы чужую память
        c.image(
            &Img {
                w: 8,
                h: 8,
                px: vec![0xFFFF_FFFF; 10],
            },
            4.0,
            4.0,
            8.0,
            8.0,
            0.0,
        );
        c.image(
            &Img {
                w: 8,
                h: 8,
                px: Vec::new(),
            },
            4.0,
            4.0,
            8.0,
            8.0,
            0.0,
        );
        c.image(
            &Img {
                w: 0,
                h: 8,
                px: vec![0xFFFF_FFFF; 64],
            },
            4.0,
            4.0,
            8.0,
            8.0,
            0.0,
        );
        c.image(
            &Img {
                w: -8,
                h: -8,
                px: vec![0xFFFF_FFFF; 64],
            },
            4.0,
            4.0,
            8.0,
            8.0,
            0.0,
        );
        assert_eq!(cv.painted(), 0);
    }
}
