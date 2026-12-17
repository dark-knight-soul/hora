// Значки интерфейса и логотип. Значок описан на сетке 24×24 отрезками, дугами и скруглёнными
// прямоугольниками; всё это собирается в один контур GDI+ и обводится пером со скруглёнными концами.
use super::draw::Ctx;
use super::theme::argb;
use crate::gdip::{Gdip, G};

/// Значки интерфейса (рисуются линиями, как в Windows 11).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Ic {
    Image,
    Grid,
    Clock,
    Palette,
    Cloud,
    Monitor,
    Sliders,
    Next,
    Folder,
    Search,
    Refresh,
    File,
    List,
    Power,
    Heart,
    HeartFull,
    Ban,
    Sparkle,
}

/// Точки («глаза», бусины списка) и ручки ползунков значка: (x, y, радиус) на сетке 24×24.
type Dots = Vec<(f32, f32, f32)>;

/// Контур одного значка: путь GDI+ и перевод координат сетки 24×24 в точки окна.
///
/// Все методы с пометкой unsafe опираются на одно условие: `path` — контур, созданный через
/// `gp.path` и ещё не удалённый (или null, если GDI+ его не создала: на пустой указатель она
/// отвечает ошибкой и ничего не делает). Его обеспечивает Ctx::icon — единственное место,
/// где Outline создаётся.
struct Outline {
    gp: &'static Gdip,
    path: G,
    x: f32,
    y: f32,
    u: f32, // размер одной клетки сетки в точках окна
}

impl Outline {
    fn tx(&self, v: f32) -> f32 {
        self.x + v * self.u
    }
    fn ty(&self, v: f32) -> f32 {
        self.y + v * self.u
    }
    /// Начать новую фигуру (не соединяя с предыдущей).
    // SAFETY: см. условие у Outline.
    unsafe fn begin(&self) {
        (self.gp.start_figure)(self.path);
    }
    /// Замкнуть текущую фигуру.
    // SAFETY: см. условие у Outline.
    unsafe fn close(&self) {
        (self.gp.close)(self.path);
    }
    /// Отрезок в текущей фигуре.
    // SAFETY: см. условие у Outline.
    unsafe fn segment(&self, a: f32, b: f32, c: f32, d: f32) {
        (self.gp.add_line)(self.path, self.tx(a), self.ty(b), self.tx(c), self.ty(d));
    }
    /// Дуга окружности, вписанной в квадрат со стороной d и левым верхним углом (x, y).
    // SAFETY: см. условие у Outline.
    unsafe fn arc_box(&self, x: f32, y: f32, d: f32, start: f32, sweep: f32) {
        (self.gp.arc)(self.path, self.tx(x), self.ty(y), d * self.u, d * self.u, start, sweep);
    }
    /// Отдельный отрезок.
    // SAFETY: см. условие у Outline.
    unsafe fn line(&self, a: f32, b: f32, c: f32, d: f32) {
        self.begin();
        self.segment(a, b, c, d);
    }
    /// Ломаная; close — замкнуть её.
    // SAFETY: см. условие у Outline.
    unsafe fn poly(&self, pts: &[(f32, f32)], close: bool) {
        self.begin();
        for w in pts.windows(2) {
            self.segment(w[0].0, w[0].1, w[1].0, w[1].1);
        }
        if close {
            self.close();
        }
    }
    /// Дуга окружности с центром (cx, cy): начальный угол и размах в градусах.
    // SAFETY: см. условие у Outline.
    unsafe fn arc(&self, cx: f32, cy: f32, r: f32, s: f32, sw: f32) {
        self.begin();
        self.arc_box(cx - r, cy - r, 2.0 * r, s, sw);
    }
    /// Окружность.
    // SAFETY: см. условие у Outline.
    unsafe fn circ(&self, cx: f32, cy: f32, r: f32) {
        self.begin();
        (self.gp.ellipse)(self.path, self.tx(cx - r), self.ty(cy - r), 2.0 * r * self.u, 2.0 * r * self.u);
    }
    /// Прямоугольник со скруглёнными углами радиуса rr.
    // SAFETY: см. условие у Outline.
    unsafe fn rrect(&self, rx: f32, ry: f32, rw: f32, rh: f32, rr: f32) {
        let (gp, path) = (self.gp, self.path);
        let d = 2.0 * rr * self.u;
        (gp.start_figure)(path);
        (gp.arc)(path, self.tx(rx), self.ty(ry), d, d, 180.0, 90.0);
        (gp.arc)(path, self.tx(rx + rw) - d, self.ty(ry), d, d, 270.0, 90.0);
        (gp.arc)(path, self.tx(rx + rw) - d, self.ty(ry + rh) - d, d, d, 0.0, 90.0);
        (gp.arc)(path, self.tx(rx), self.ty(ry + rh) - d, d, d, 90.0, 90.0);
        (gp.close)(path);
    }

    /// Значки разделов (боковое меню); остальные значки передаёт в `action`.
    // SAFETY: см. условие у Outline.
    unsafe fn section(&self, ic: Ic, dots: &mut Dots, knobs: &mut Dots) {
        match ic {
            Ic::Image => {
                self.rrect(3.0, 5.0, 18.0, 14.0, 3.0);
                self.poly(&[(6.5, 16.0), (10.5, 11.5), (13.5, 14.5), (15.5, 12.5), (18.0, 15.0)], false);
                dots.push((15.5, 9.0, 1.6));
            }
            Ic::Grid => {
                self.rrect(4.0, 4.0, 7.0, 7.0, 2.0);
                self.rrect(13.0, 4.0, 7.0, 7.0, 2.0);
                self.rrect(4.0, 13.0, 7.0, 7.0, 2.0);
                self.rrect(13.0, 13.0, 7.0, 7.0, 2.0);
            }
            Ic::Clock => {
                self.circ(12.0, 12.0, 8.5);
                self.poly(&[(12.0, 7.5), (12.0, 12.0), (15.0, 14.0)], false);
            }
            Ic::Palette => {
                self.circ(12.0, 12.0, 8.5);
                self.circ(14.6, 15.6, 1.9);
                dots.push((8.3, 10.6, 1.35));
                dots.push((12.0, 7.9, 1.35));
                dots.push((15.7, 10.6, 1.35));
            }
            Ic::Cloud => {
                self.begin();
                self.arc_box(4.5, 11.0, 7.0, 90.0, 180.0);
                self.arc_box(8.0, 6.5, 9.0, 180.0, 180.0);
                self.arc_box(13.5, 11.0, 7.0, 270.0, 180.0);
                self.close();
            }
            Ic::Monitor => {
                self.rrect(3.0, 4.0, 18.0, 12.5, 2.5);
                self.line(12.0, 16.5, 12.0, 19.5);
                self.line(8.0, 19.8, 16.0, 19.8);
            }
            Ic::Sliders => {
                self.line(4.0, 7.0, 20.0, 7.0);
                self.line(4.0, 12.0, 20.0, 12.0);
                self.line(4.0, 17.0, 20.0, 17.0);
                knobs.push((9.0, 7.0, 2.4));
                knobs.push((15.0, 12.0, 2.4));
                knobs.push((8.0, 17.0, 2.4));
            }
            Ic::Sparkle => {
                // четырёхлучевая звёздочка и маленькая рядом
                let big = [
                    (10.0, 3.5),
                    (11.6, 9.4),
                    (17.5, 11.0),
                    (11.6, 12.6),
                    (10.0, 18.5),
                    (8.4, 12.6),
                    (2.5, 11.0),
                    (8.4, 9.4),
                ];
                self.poly(&big, true);
                let small = [
                    (18.0, 15.0),
                    (18.7, 17.3),
                    (21.0, 18.0),
                    (18.7, 18.7),
                    (18.0, 21.0),
                    (17.3, 18.7),
                    (15.0, 18.0),
                    (17.3, 17.3),
                ];
                self.poly(&small, true);
            }
            other => self.action(other, dots),
        }
    }

    /// Значки действий (на кнопках).
    // SAFETY: см. условие у Outline.
    unsafe fn action(&self, ic: Ic, dots: &mut Dots) {
        match ic {
            Ic::Next => {
                self.line(5.0, 12.0, 19.0, 12.0);
                self.poly(&[(13.5, 6.5), (19.0, 12.0), (13.5, 17.5)], false);
            }
            Ic::Folder => {
                self.poly(&[(3.0, 18.5), (3.0, 6.0), (9.5, 6.0), (11.5, 8.5), (21.0, 8.5), (21.0, 18.5)], true);
            }
            Ic::Search => {
                self.circ(10.5, 10.5, 6.0);
                self.line(15.0, 15.0, 20.0, 20.0);
            }
            Ic::Refresh => {
                self.arc(12.0, 12.0, 7.5, -40.0, 300.0);
                self.poly(&[(6.7, 2.3), (10.7, 4.6), (7.8, 8.2)], false);
            }
            Ic::File => {
                self.rrect(5.5, 3.0, 13.0, 18.0, 2.5);
                self.line(8.5, 9.0, 15.5, 9.0);
                self.line(8.5, 12.5, 15.5, 12.5);
                self.line(8.5, 16.0, 13.0, 16.0);
            }
            Ic::List => {
                self.line(9.0, 7.0, 19.0, 7.0);
                self.line(9.0, 12.0, 19.0, 12.0);
                self.line(9.0, 17.0, 19.0, 17.0);
                dots.push((5.0, 7.0, 1.3));
                dots.push((5.0, 12.0, 1.3));
                dots.push((5.0, 17.0, 1.3));
            }
            Ic::Power => {
                self.arc(12.0, 13.0, 7.5, 300.0, 300.0);
                self.line(12.0, 3.5, 12.0, 11.0);
            }
            Ic::Heart | Ic::HeartFull => {
                // две дуги-«доли» сверху и острый низ
                self.begin();
                self.arc_box(4.0, 5.0, 8.0, 135.0, 225.0);
                self.arc_box(12.0, 5.0, 8.0, 180.0, 225.0);
                self.segment(18.83, 11.83, 12.0, 19.5);
                self.close();
            }
            Ic::Ban => {
                self.circ(12.0, 12.0, 8.5);
                self.line(6.0, 6.0, 18.0, 18.0);
            }
            // значки разделов рисует `section`; перечислены явно, чтобы новый значок нельзя было забыть
            Ic::Image | Ic::Grid | Ic::Clock | Ic::Palette | Ic::Cloud | Ic::Monitor | Ic::Sliders | Ic::Sparkle => {}
        }
    }
}

impl Ctx<'_> {
    /// Рисует значок размером size×size (сетка 24×24). bg — цвет фона под значком (для «ручек» ползунков).
    pub(super) fn icon(&self, ic: Ic, x: f32, y: f32, size: f32, color: u32, bg: u32) {
        if self.dry || !self.visible(y, size) {
            return;
        }
        let u = size / 24.0;
        let gp = self.gp;
        // SAFETY: self.g — живой холст кадра (см. Ctx). Контур создаётся здесь и удаляется здесь же, после
        // последнего обращения к нему, — это и есть условие Outline. Кисть и перо тоже живут только здесь.
        unsafe {
            let mut path: G = std::ptr::null_mut();
            (gp.path)(0, &mut path);
            let o = Outline { gp, path, x, y, u };
            let mut dots: Dots = Vec::new();
            let mut knobs: Dots = Vec::new();
            o.section(ic, &mut dots, &mut knobs);
            if matches!(ic, Ic::HeartFull) {
                let mut b: G = std::ptr::null_mut();
                (gp.solid)(color, &mut b);
                (gp.fill_path)(self.g, b, path);
                (gp.del_brush)(b);
            }
            let mut pen: G = std::ptr::null_mut();
            (gp.pen)(color, (1.8 * u).max(1.2), 2, &mut pen);
            (gp.pen_start_cap)(pen, 2); // скруглённые концы
            (gp.pen_end_cap)(pen, 2);
            (gp.pen_join)(pen, 2); // скруглённые изломы
            (gp.draw_path)(self.g, pen, path);
            (gp.del_pen)(pen);
            (gp.del_path)(path);
            for (cx, cy, r) in dots {
                self.circle(o.tx(cx), o.ty(cy), r * u, color);
            }
            for (cx, cy, r) in knobs {
                self.circle(o.tx(cx), o.ty(cy), r * u + 0.5, bg);
                self.ring(o.tx(cx), o.ty(cy), r * u, color, (1.8 * u).max(1.2));
            }
        }
    }

    /// Логотип Hora размером size×size (тот же рисунок, что у значка программы, сетка 120×120).
    pub(super) fn logo(&self, x: f32, y: f32, size: f32) {
        if self.dry {
            return;
        }
        let u = size / 120.0;
        self.fill_rr(x, y, size, size, 28.0 * u, argb(244, 237, 228));
        let gp = self.gp;
        // SAFETY: self.g — живой холст кадра (см. Ctx); контур и перо создаются и удаляются здесь же по одному разу.
        unsafe {
            let mut path: G = std::ptr::null_mut();
            (gp.path)(0, &mut path);
            (gp.start_figure)(path);
            let pts = [(28.0, 100.0), (47.0, 40.0), (60.0, 74.0), (73.0, 40.0), (92.0, 100.0)];
            for w in pts.windows(2) {
                (gp.add_line)(path, x + w[0].0 * u, y + w[0].1 * u, x + w[1].0 * u, y + w[1].1 * u);
            }
            let mut pen: G = std::ptr::null_mut();
            (gp.pen)(argb(31, 36, 51), (10.0 * u).max(2.0), 2, &mut pen);
            (gp.pen_start_cap)(pen, 2);
            (gp.pen_end_cap)(pen, 2);
            (gp.pen_join)(pen, 2);
            (gp.draw_path)(self.g, pen, path);
            (gp.del_pen)(pen);
            (gp.del_path)(path);
        }
        self.circle(x + 86.0 * u, y + 26.0 * u, (8.0 * u).max(2.0), argb(232, 118, 58));
    }
}

#[cfg(test)]
mod tests {
    use super::super::draw::testkit::Canvas;
    use super::*;

    const ALL: [Ic; 18] = [
        Ic::Image,
        Ic::Grid,
        Ic::Clock,
        Ic::Palette,
        Ic::Cloud,
        Ic::Monitor,
        Ic::Sliders,
        Ic::Next,
        Ic::Folder,
        Ic::Search,
        Ic::Refresh,
        Ic::File,
        Ic::List,
        Ic::Power,
        Ic::Heart,
        Ic::HeartFull,
        Ic::Ban,
        Ic::Sparkle,
    ];

    #[test]
    fn every_icon_draws_inside_its_box() {
        let cv = Canvas::new(48, 48);
        let c = cv.ctx();
        for (i, ic) in ALL.iter().enumerate() {
            cv.clear();
            c.icon(*ic, 12.0, 12.0, 24.0, 0xFFFF_FFFF, 0xFF00_0000);
            assert!(cv.painted() >= 20, "значок №{i} почти ничего не нарисовал");
            // сетка 24×24 плюс точка запаса на толщину линии
            assert_eq!(cv.painted_outside(11, 11, 37, 37), 0, "значок №{i} вылез за свою клетку");
        }
    }

    #[test]
    fn icons_differ_from_each_other() {
        let cv = Canvas::new(48, 48);
        let c = cv.ctx();
        let mut seen: Vec<Vec<bool>> = Vec::new();
        for (i, ic) in ALL.iter().enumerate() {
            cv.clear();
            c.icon(*ic, 12.0, 12.0, 24.0, 0xFFFF_FFFF, 0xFF00_0000);
            let shape: Vec<bool> = (0..48 * 48).map(|k| cv.px(k % 48, k / 48) != 0).collect();
            assert!(!seen.contains(&shape), "значок №{i} повторяет один из предыдущих");
            seen.push(shape);
        }
    }

    #[test]
    fn full_heart_is_filled_and_plain_heart_is_an_outline() {
        let cv = Canvas::new(48, 48);
        let c = cv.ctx();
        c.icon(Ic::Heart, 12.0, 12.0, 24.0, 0xFFFF_0000, 0);
        let outline = cv.painted();
        assert_eq!(cv.px(24, 24), 0, "у контура середина пустая");
        cv.clear();
        c.icon(Ic::HeartFull, 12.0, 12.0, 24.0, 0xFFFF_0000, 0);
        assert_eq!(cv.px(24, 24), 0xFF0000, "у полного сердца — залита");
        assert!(cv.painted() > outline);
    }

    #[test]
    fn icon_scales_with_its_size() {
        let cv = Canvas::new(120, 120);
        let c = cv.ctx();
        c.icon(Ic::Clock, 4.0, 4.0, 24.0, 0xFFFF_FFFF, 0);
        let small = cv.painted();
        assert_eq!(cv.painted_outside(3, 3, 29, 29), 0);
        cv.clear();
        c.icon(Ic::Clock, 4.0, 4.0, 96.0, 0xFFFF_FFFF, 0);
        assert!(cv.painted() > small * 4, "вчетверо крупнее — заметно больше точек");
        assert!(cv.painted_outside(3, 3, 29, 29) > 0, "и вышел за клетку маленького значка");
        assert_eq!(cv.painted_outside(3, 3, 101, 101), 0, "но не за свою");
    }

    #[test]
    fn icon_out_of_view_is_not_drawn() {
        let cv = Canvas::new(48, 48);
        let c = cv.ctx();
        c.icon(Ic::Clock, 12.0, 60.0, 24.0, 0xFFFF_FFFF, 0);
        c.icon(Ic::Clock, 12.0, -30.0, 24.0, 0xFFFF_FFFF, 0);
        assert_eq!(cv.painted(), 0);
    }

    #[test]
    fn logo_is_a_light_tile_with_mountains_and_the_sun() {
        let cv = Canvas::new(40, 40);
        let c = cv.ctx();
        c.logo(4.0, 4.0, 32.0);
        assert_eq!(cv.px(20, 7), 0xF4EDE4, "светлая плитка");
        assert_eq!(cv.px(26, 10), 0xE8763A, "солнце справа сверху");
        assert_eq!(cv.px(20, 23), 0x1F2433, "тёмный штрих гор посередине");
        assert_eq!(cv.px(4, 4), 0, "углы плитки скруглены");
        // точка запаса: сглаженный край плитки задевает соседнюю точку
        assert_eq!(cv.painted_outside(3, 3, 37, 37), 0);
    }
}
