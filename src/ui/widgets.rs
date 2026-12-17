// Готовые элементы окна: карточка, заголовок, кнопка, «таблетки», переключатель, ползунок, сетка 3×3.
// Каждый рисует себя, записывает область нажатия и возвращает, где кончился (или свою ширину).
use super::anim::ease_out;
use super::draw::Ctx;
use super::icons::Ic;
use super::theme::{accent, accent_hover, argb_of, bg, border, btn, btn_border, btn_hover, card, card_hover, danger, danger_hover};
use super::theme::{focus_gap, focus_ring, grid_cell, grid_dot, hot, knob_off, knob_on, mix_argb, outline, slider_knob};
use super::theme::{switch_off, t_btn, t_main, t_on_accent, t_on_danger, t_sec, track};
use super::F;
use crate::config::Position;
use crate::i18n::tr;
use crate::menu::{Command, POSITIONS};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK};

impl Ctx<'_> {
    /// Рамка элемента в высокой контрастности: там элементы различают по рамкам, а не по оттенку
    /// заливки. Под мышью рамка толще и цвета «ссылки» — так видно, на что наведено.
    /// В обычных темах ничего не рисует. id — номер элемента (0 — на него нельзя навести);
    /// bold — рамка толще обычной: так отмечено выбранное.
    #[allow(clippy::too_many_arguments)] // место, скругление, номер и толщина — как у stroke_rr
    pub(super) fn edge(&self, x: f32, y: f32, w: f32, h: f32, r: f32, id: usize, bold: bool) {
        if let Some(line) = outline() {
            self.edge_in(x, y, w, h, r, id, bold, line);
        }
    }

    /// То же цветом line (у кнопок рамка — системного цвета «текст кнопки», а не «текст окна»).
    #[allow(clippy::too_many_arguments)] // место, скругление, номер, толщина и цвет
    fn edge_in(&self, x: f32, y: f32, w: f32, h: f32, r: f32, id: usize, bold: bool, line: u32) {
        let hovered = self.hv(id) > 0.5;
        let color = if hovered { hot() } else { line };
        let width = self.p(if hovered || bold { 2.0 } else { 1.0 });
        // линия ложится ровно на крайние точки элемента и внутрь от них, а не размазывается по двум
        // соседним точкам (у GDI+ целая координата — это середина точки)
        let o = (width - 1.0) / 2.0;
        self.stroke_rr(x + o, y + o, w - o * 2.0, h - o * 2.0, r, color, width);
    }

    /// Сообщение, которое жалко обрезать (текст ошибки). Помещается в одну строку — рисуется как
    /// обычная строка высотой line; длинное переносится по словам, но не больше чем на max_h по
    /// высоте (дальше — многоточие). Возвращает занятую высоту.
    #[allow(clippy::too_many_arguments)] // место, текст, шрифт и цвет — как у text
    pub(super) fn message(&mut self, x: f32, y: f32, w: f32, line: f32, max_h: f32, s: &str, f: F, color: u32) -> f32 {
        if self.text_w(s, f) <= w {
            self.text(x, y, w, line, s, f, color, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            return line;
        }
        let h = self.wrapped_h(s, f, w).clamp(line, max_h.max(line));
        // DT_EDITCONTROL — не рисовать строку, которая не влезла по высоте целиком
        self.text(x, y, w, h, s, f, color, DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS);
        h
    }

    /// Карточка со скруглёнными углами вокруг содержимого. Сначала «сухой прогон» узнаёт высоту,
    /// потом рисуется фон и само содержимое. Возвращает y под карточкой.
    pub(super) fn card(&mut self, x: f32, y: f32, w: f32, mut f: impl FnMut(&mut Self, f32, f32, f32) -> f32) -> f32 {
        let pad = self.p(18.0);
        let was = self.dry;
        self.dry = true;
        let end = f(self, x + pad, y + pad, w - pad * 2.0);
        self.dry = was;
        let h = end - y + pad;
        self.fill_rr(x, y, w, h, self.p(16.0), card());
        self.edge(x, y, w, h, self.p(16.0), 0, false);
        f(self, x + pad, y + pad, w - pad * 2.0);
        y + h + self.p(12.0)
    }

    /// Заголовок внутри карточки; возвращает y под ним.
    pub(super) fn head(&mut self, x: f32, y: f32, w: f32, title: &str, hint: &str) -> f32 {
        self.text(x, y, w, self.p(22.0), title, F::H2, t_main(), DT_LEFT | DT_VCENTER | DT_SINGLELINE);
        let mut y = y + self.p(24.0);
        if !hint.is_empty() {
            self.text(
                x,
                y,
                w,
                self.p(20.0),
                hint,
                F::Small,
                t_sec(),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            y += self.p(22.0);
        }
        y + self.p(8.0)
    }

    /// Карточка «заголовок + таблетки выбора».
    pub(super) fn group(&mut self, x: f32, y: f32, w: f32, title: &str, hint: &str, items: &[(String, usize, bool)]) -> f32 {
        self.card(x, y, w, |c, x, y, w| {
            let y = c.head(x, y, w, title, hint);
            c.chips(x, y, w, items)
        })
    }

    /// Ползунок: дорожка-«таблетка», заполненная часть и круглая ручка; value — от 0 до 1.
    pub(super) fn slider(&mut self, x: f32, y: f32, w: f32, value: f32, id: usize) {
        let h = self.p(28.0);
        let th = self.p(6.0);
        let r = self.p(10.0);
        let (tx, tw) = (x + r, w - r * 2.0);
        let cy = y + h / 2.0;
        let v = value.clamp(0.0, 1.0);
        self.fill_rr(tx, cy - th / 2.0, tw, th, th / 2.0, track());
        self.fill_rr(tx, cy - th / 2.0, (tw * v).max(th), th, th / 2.0, accent());
        let kx = tx + tw * v;
        let rr = r + self.p(2.0) * self.hv(id);
        self.circle(kx, cy, rr, slider_knob());
        self.ring(kx, cy, rr, accent(), self.p(2.0));
        self.hit(x, y, w, h, id);
        if !self.dry {
            self.slider_track = Some((tx, tw));
        }
    }

    /// Ширина кнопки-«таблетки» с такой подписью (и значком, если он есть).
    fn btn_w(&self, label: &str, ic: Option<Ic>) -> f32 {
        self.text_w(label, F::Body) + self.p(40.0) + if ic.is_some() { self.p(18.0) + self.p(8.0) } else { 0.0 }
    }

    /// Ряд кнопок: стоят друг за другом через 8 точек, а та, что не поместилась в ширину w,
    /// переносится на следующую строку (в узком окне и при крупном тексте кнопки раньше вылезали
    /// за карточку и за край окна). Кнопка — (подпись, номер, вид, значок), как у btn.
    /// Возвращает y под последней строкой кнопок.
    pub(super) fn btn_row(&mut self, x: f32, y: f32, w: f32, items: &[(&str, usize, u8, Option<Ic>)]) -> f32 {
        let (h, gap) = (self.p(38.0), self.p(8.0));
        let (mut bx, mut by) = (x, y);
        for &(label, id, kind, ic) in items {
            if bx > x && bx + self.btn_w(label, ic) > x + w + 0.5 {
                bx = x;
                by += h + gap;
            }
            bx += self.btn(bx, by, label, id, kind, ic) + gap;
        }
        by + h
    }

    /// Высота ряда кнопок в колонке шириной w (одна строка — 38 точек макета), без рисования.
    pub(super) fn btn_row_h(&mut self, w: f32, items: &[(&str, usize, u8, Option<Ic>)]) -> f32 {
        let was = self.dry;
        self.dry = true;
        let h = self.btn_row(0.0, 0.0, w, items);
        self.dry = was;
        h
    }

    /// Кнопка-«таблетка» со значком; возвращает её ширину. kind: 0 обычная, 1 главная, 2 опасная.
    pub(super) fn btn(&mut self, x: f32, y: f32, label: &str, id: usize, kind: u8, ic: Option<Ic>) -> f32 {
        let h = self.p(38.0);
        let isz = self.p(18.0);
        let w = self.btn_w(label, ic);
        let hv = self.hv(id);
        let (fill, tc) = match kind {
            1 => (mix_argb(accent(), accent_hover(), hv), t_on_accent()),
            2 => (mix_argb(danger(), danger_hover(), hv), t_on_danger()),
            _ => (mix_argb(btn(), btn_hover(), hv), t_btn()),
        };
        self.fill_rr(x, y, w, h, h / 2.0, fill);
        match outline() {
            // высокая контрастность: у обычной кнопки рамка цвета её текста, у главной — толще
            Some(line) => self.edge_in(x, y, w, h, h / 2.0, id, kind != 0, if kind == 0 { btn_border() } else { line }),
            None if kind == 0 => self.stroke_rr(x + 0.5, y + 0.5, w - 1.0, h - 1.0, h / 2.0, btn_border(), 1.0),
            None => {}
        }
        let mut tx = x + self.p(20.0);
        if let Some(ic) = ic {
            self.icon(ic, tx, y + (h - isz) / 2.0, isz, argb_of(tc), fill);
            tx += isz + self.p(8.0);
        }
        self.text(
            tx,
            y,
            w - (tx - x) - self.p(16.0),
            h,
            label,
            F::Body,
            tc,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        self.hit(x, y, w, h, id);
        w
    }

    /// Ряд «таблеток» с переносом строк; возвращает y под ними.
    pub(super) fn chips(&mut self, x: f32, y: f32, w: f32, items: &[(String, usize, bool)]) -> f32 {
        let h = self.p(32.0);
        let gap = self.p(8.0);
        let pad = self.p(15.0);
        let (mut cx, mut cy) = (x, y);
        self.group_begin(false);
        for (label, id, on) in items {
            let cw = self.text_w(label, F::Body) + pad * 2.0;
            if cx > x && cx + cw > x + w {
                cx = x;
                cy += h + gap;
            }
            let hv = self.hv(*id);
            let fill = if *on {
                mix_argb(accent(), accent_hover(), hv)
            } else {
                mix_argb(card(), card_hover(), hv)
            };
            self.fill_rr(cx, cy, cw, h, h / 2.0, fill);
            if !*on {
                self.stroke_rr(cx + 0.5, cy + 0.5, cw - 1.0, h - 1.0, h / 2.0, border(), 1.0);
            }
            self.edge(cx, cy, cw, h, h / 2.0, *id, *on);
            self.text(
                cx,
                cy,
                cw,
                h,
                label,
                F::Body,
                if *on { t_on_accent() } else { t_main() },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            self.hit_as(cx, cy, cw, h, *id, -1.0, *on);
            cx += cw + gap;
        }
        self.group_end();
        cy + h
    }

    /// Строка-карточка с переключателем справа; возвращает y под ней.
    #[allow(clippy::too_many_arguments)] // место, две подписи, состояние и номер — меньше не выходит
    pub(super) fn toggle(&mut self, x: f32, y: f32, w: f32, label: &str, hint: &str, on: bool, id: usize) -> f32 {
        let h = self.p(if hint.is_empty() { 50.0 } else { 62.0 });
        self.fill_rr(x, y, w, h, self.p(16.0), mix_argb(card(), card_hover(), self.hv(id)));
        self.edge(x, y, w, h, self.p(16.0), id, false);
        let tx = x + self.p(18.0);
        if hint.is_empty() {
            self.text(
                tx,
                y,
                w - self.p(90.0),
                h,
                label,
                F::Body,
                t_main(),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
        } else {
            self.text(
                tx,
                y + self.p(10.0),
                w - self.p(90.0),
                self.p(22.0),
                label,
                F::Body,
                t_main(),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE,
            );
            self.text(
                tx,
                y + self.p(32.0),
                w - self.p(90.0),
                self.p(20.0),
                hint,
                F::Small,
                t_sec(),
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        // переключатель
        let (sw, sh) = (self.p(44.0), self.p(24.0));
        let sx = x + w - sw - self.p(18.0);
        let sy = y + (h - sh) / 2.0;
        // насколько переключатель «включён» (0..1) — во время щелчка ручка плавно переезжает
        let k = match self.switch_anim {
            Some((sid, t, to_on)) if sid == id => {
                let e = ease_out(t);
                if to_on {
                    e
                } else {
                    1.0 - e
                }
            }
            _ => {
                if on {
                    1.0
                } else {
                    0.0
                }
            }
        };
        if k < 1.0 {
            self.stroke_rr(sx + 0.5, sy + 0.5, sw - 1.0, sh - 1.0, sh / 2.0, switch_off(), self.p(1.5));
        }
        if k > 0.0 {
            self.fill_rr(sx, sy, sw, sh, sh / 2.0, mix_argb(accent() & 0x00FF_FFFF, accent(), k));
        }
        // в высокой контрастности у включённого переключателя тоже есть рамка
        self.edge(sx, sy, sw, sh, sh / 2.0, 0, false);
        let kx = sx + sh / 2.0 + (sw - sh) * k;
        let kr = sh / 2.0 - self.p(6.0) + self.p(2.0) * k;
        self.circle(kx, sy + sh / 2.0, kr, mix_argb(knob_off(), knob_on(), k));
        self.hit_as(x, y, w, h, id, self.p(16.0), false);
        y + h + self.p(12.0)
    }

    /// Рамка фокуса клавиатуры вокруг области r: повторяет форму элемента (rad — его скругление,
    /// меньше нуля — «таблетка») и стоит чуть снаружи, не закрывая сам элемент.
    pub(super) fn focus_frame(&self, r: &RECT, rad: f32) {
        let (x, y) = (r.left as f32, r.top as f32);
        let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
        let rad = if rad < 0.0 { w.min(h) / 2.0 } else { rad };
        // под рамкой — тонкая линия цвета фона окна: отделяет рамку от элемента того же тона
        // (кнопки поверх миниатюры обоев, выбранная «таблетка»)
        let gap = self.p(1.5);
        self.stroke_rr(x - gap, y - gap, w + gap * 2.0, h + gap * 2.0, rad + gap, focus_gap(), self.p(1.5));
        let out = self.p(3.0);
        self.stroke_rr(x - out, y - out, w + out * 2.0, h + out * 2.0, rad + out, focus_ring(), self.p(2.0));
    }

    /// Сетка 3×3 для выбора положения на экране; возвращает y под ней.
    /// `cmd` — команда клетки по индексу положения в POSITIONS (место часов или место погоды).
    pub(super) fn pos_grid(&mut self, x: f32, y: f32, w: f32, current: Position, cmd: fn(usize) -> Command) -> f32 {
        // клетки сетки слева направо и сверху вниз — так же, как положения стоят на экране
        let grid = [
            Position::TopLeft,
            Position::Top,
            Position::TopRight,
            Position::Left,
            Position::Center,
            Position::Right,
            Position::BottomLeft,
            Position::Bottom,
            Position::BottomRight,
        ];
        let (gw, gh) = (self.p(54.0), self.p(32.0));
        self.fill_rr(x, y, gw * 3.0 + self.p(24.0), gh * 3.0 + self.p(24.0), self.p(14.0), bg());
        self.edge(x, y, gw * 3.0 + self.p(24.0), gh * 3.0 + self.p(24.0), self.p(14.0), 0, false);
        self.group_begin(true);
        for (k, name) in grid.iter().enumerate() {
            let idx = POSITIONS.iter().position(|(v, _)| v == name).unwrap_or(0);
            let id = cmd(idx).id();
            let bx = x + self.p(8.0) + (k % 3) as f32 * (gw + self.p(4.0));
            let by = y + self.p(8.0) + (k / 3) as f32 * (gh + self.p(4.0));
            let on = current == *name;
            self.fill_rr(
                bx,
                by,
                gw,
                gh,
                self.p(9.0),
                if on {
                    accent()
                } else {
                    mix_argb(grid_cell(), card_hover(), self.hv(id))
                },
            );
            self.edge(bx, by, gw, gh, self.p(9.0), id, on);
            self.circle(bx + gw / 2.0, by + gh / 2.0, self.p(3.5), if on { knob_on() } else { grid_dot() });
            self.hit_as(bx, by, gw, gh, id, self.p(9.0), on);
        }
        self.group_end();
        let pname = POSITIONS.iter().find(|(v, _)| *v == current).map(|(_, t)| tr(t)).unwrap_or("");
        self.text(
            x + gw * 3.0 + self.p(44.0),
            y,
            w,
            gh * 3.0 + self.p(24.0),
            pname,
            F::Body,
            t_sec(),
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        y + gh * 3.0 + self.p(24.0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::draw::testkit::Canvas;
    use super::super::theme::{argb, contrast_ratio};
    use super::*;

    /// Цвет GDI+ в том виде, в каком его показывает холст теста (без старшего байта).
    fn shown(color: u32) -> u32 {
        color & 0x00FF_FFFF
    }

    fn area(c: &Ctx, i: usize) -> (i32, i32, i32, i32, usize) {
        let (r, id) = c.hits[i];
        (r.left, r.top, r.right, r.bottom, id)
    }

    #[test]
    fn outlines_appear_only_in_high_contrast() {
        use super::super::access::SysColors;
        use super::super::theme::{set_palette, Palette};
        let cv = Canvas::new(240, 120);
        // обычная тема: рамки нет вовсе — у края карточки её же заливка (кадр прежний до точки)
        set_palette(Palette::DARK);
        let mut c = cv.ctx();
        c.card(10.0, 10.0, 200.0, |_, _, y, _| y + 40.0);
        let before = cv.pixels();
        assert_eq!(cv.px(110, 11), shown(card()));
        c.edge(10.0, 10.0, 200.0, 76.0, 16.0, 0, true);
        assert!(cv.pixels() == before, "edge в обычной теме ничего не рисует");
        drop(c);
        // высокая контрастность (белое на чёрном): карточка того же цвета, что и фон, —
        // её видно по рамке цвета текста
        let sys = SysColors::fake(true);
        set_palette(Palette::contrast(&sys));
        cv.clear();
        let mut c = cv.ctx();
        c.card(10.0, 10.0, 200.0, |_, _, y, _| y + 40.0);
        assert_eq!(cv.px(110, 10), 0xFFFFFF, "верхняя линия рамки — цвета текста, чёткая");
        assert_eq!(cv.px(110, 11), 0x000000, "в одну точку толщиной");
        assert_eq!(cv.px(110, 40), 0x000000, "внутри — фон окна");
        // кнопка под мышью: рамка толще и цвета «ссылки»
        cv.clear();
        (c.hover, c.hover_t) = (5, 1.0);
        c.btn(10.0, 10.0, "OK", 5, 0, None);
        assert_eq!(cv.px(40, 10), 0x8080FF);
        assert_eq!(cv.px(40, 11), 0x8080FF, "две точки толщиной");
        assert_eq!(cv.px(40, 13), 0x000000);
        // без мыши — рамка цвета «текст кнопки» в одну точку
        cv.clear();
        (c.hover, c.hover_t) = (0, 1.0);
        c.btn(10.0, 10.0, "OK", 5, 0, None);
        assert_eq!(cv.px(40, 10), 0xFFFF00);
        assert_eq!(cv.px(40, 11), 0x000000);
        // выбранная «таблетка» залита цветом выделения — и текст на ней цвета «текст на выделении»
        cv.clear();
        c.chips(10.0, 10.0, 220.0, &[("One".into(), 7, true), ("Two".into(), 8, false)]);
        assert_eq!(cv.px(16, 26), 0x1AEBFF);
        assert_eq!(c.texts[c.texts.len() - 2].color, sys.highlight_text);
        assert_eq!(c.texts[c.texts.len() - 1].color, sys.window_text);
        drop(c);
        set_palette(Palette::DARK);
    }

    #[test]
    fn button_row_wraps_instead_of_leaving_the_card() {
        let cv = Canvas::new(400, 160);
        let mut c = cv.ctx();
        let items = [("First", 1, 1, None), ("Second", 2, 0, None), ("Third", 3, 0, None)];
        let widths: Vec<f32> = items.iter().map(|i| c.btn_w(i.0, i.3)).collect();
        // места хватает — один ряд через 8 точек, как раньше
        let all = widths.iter().sum::<f32>() + 16.0;
        assert_eq!(c.btn_row(10.0, 10.0, all, &items), 10.0 + 38.0);
        assert_eq!(c.hits.len(), 3);
        assert_eq!(c.hits[1].0.left, (10.0 + widths[0] + 8.0) as i32);
        assert_eq!(c.hits[2].0.left, (10.0 + widths[0] + widths[1] + 16.0) as i32);
        assert!(c.hits.iter().all(|h| h.0.top == 10));
        // на точку уже — третья кнопка уходит на вторую строку, к левому краю
        c.hits.clear();
        assert_eq!(c.btn_row(10.0, 10.0, all - 1.0, &items), 10.0 + 38.0 + 8.0 + 38.0);
        assert_eq!((c.hits[2].0.left, c.hits[2].0.top), (10, 56));
        assert!(c.hits.iter().all(|h| h.0.right as f32 <= 10.0 + all));
        // совсем узко — по кнопке в строке; первая остаётся на месте, даже если шире колонки
        c.hits.clear();
        assert_eq!(c.btn_row(10.0, 10.0, 20.0, &items), 10.0 + 3.0 * 38.0 + 2.0 * 8.0);
        assert_eq!(c.hits.iter().map(|h| h.0.top).collect::<Vec<_>>(), vec![10, 56, 102]);
        // высота ряда без рисования — та же, и областей нажатия она не оставляет
        c.hits.clear();
        assert_eq!(c.btn_row_h(all - 1.0, &items), 38.0 + 8.0 + 38.0);
        assert!(c.hits.is_empty() && !c.dry);
    }

    #[test]
    fn long_message_wraps_instead_of_being_cut() {
        let cv = Canvas::new(400, 200);
        let mut c = cv.ctx();
        // короткое — обычная строка заданной высоты
        assert_eq!(c.message(10.0, 10.0, 300.0, 22.0, 66.0, "Short", F::Body, t_main()), 22.0);
        assert_ne!(c.texts[0].flags & DT_SINGLELINE, 0);
        // длинное — переносится по словам и занимает больше одной строки, но не больше отведённого
        let long = "word ".repeat(40);
        let h = c.message(10.0, 40.0, 300.0, 22.0, 66.0, &long, F::Body, t_main());
        assert!(h > 22.0 && h <= 66.0, "высота {h}");
        assert_ne!(c.texts[1].flags & DT_WORDBREAK, 0);
        assert_eq!(c.texts[1].flags & DT_SINGLELINE, 0);
        assert_eq!((c.texts[1].r.bottom - c.texts[1].r.top) as f32, h);
        // место под три строки: четвёртая не рисуется, в конце — многоточие
        assert_ne!(c.texts[1].flags & DT_END_ELLIPSIS, 0);
    }

    #[test]
    fn card_measures_first_and_draws_second() {
        let cv = Canvas::new(240, 120);
        let mut c = cv.ctx();
        let mut calls: Vec<(bool, f32, f32, f32)> = Vec::new();
        let end = c.card(10.0, 10.0, 200.0, |c, x, y, w| {
            calls.push((c.dry, x, y, w));
            c.fill_rr(x, y, w, 30.0, 0.0, argb(255, 0, 0));
            c.hit(x, y, w, 30.0, 5);
            y + 30.0
        });
        // поля по 18 со всех сторон: содержимое 30 → карточка 66, под ней отступ 12
        assert_eq!(end, 10.0 + 66.0 + 12.0);
        assert_eq!(
            calls,
            [(true, 28.0, 28.0, 164.0), (false, 28.0, 28.0, 164.0)],
            "сначала сухой прогон, потом настоящий"
        );
        assert!(!c.dry, "после карточки кисть снова рисует");
        assert_eq!(c.hits.len(), 1, "область нажатия записана один раз, а не дважды");
        assert_eq!(cv.px(100, 40), 0xFF0000, "содержимое нарисовано");
        assert_eq!(cv.px(16, 40), shown(card()), "вокруг него — фон карточки");
        assert_eq!(cv.px(100, 72), shown(card()));
        assert_eq!(cv.px(100, 80), 0, "ниже карточки пусто");
    }

    #[test]
    fn card_inside_a_dry_run_stays_dry() {
        let cv = Canvas::new(240, 120);
        let mut c = cv.ctx();
        c.dry = true;
        let end = c.card(10.0, 10.0, 200.0, |c, x, y, w| {
            c.fill_rr(x, y, w, 30.0, 0.0, argb(255, 0, 0));
            y + 30.0
        });
        assert_eq!(end, 88.0, "высота считается так же");
        assert!(c.dry);
        assert_eq!(cv.painted(), 0);
    }

    #[test]
    fn head_height_depends_on_the_hint() {
        let cv = Canvas::new(240, 120);
        let mut c = cv.ctx();
        assert_eq!(c.head(10.0, 10.0, 200.0, "Title", ""), 10.0 + 24.0 + 8.0);
        assert_eq!(c.texts.len(), 1);
        assert_eq!(c.head(10.0, 10.0, 200.0, "Title", "Hint"), 10.0 + 24.0 + 22.0 + 8.0);
        assert_eq!(c.texts.len(), 3, "заголовок и подсказка — две строки");
    }

    #[test]
    fn toggle_reports_its_height_and_click_area() {
        let cv = Canvas::new(340, 200);
        let mut c = cv.ctx();
        assert_eq!(c.toggle(10.0, 10.0, 300.0, "Label", "", true, 77), 10.0 + 50.0 + 12.0);
        assert_eq!(
            area(&c, 0),
            (10, 10, 310, 60, 77),
            "нажимается вся строка, а не только переключатель"
        );
        assert_eq!(c.texts.len(), 1);
        assert_eq!(c.toggle(10.0, 100.0, 300.0, "Label", "Hint", false, 78), 100.0 + 62.0 + 12.0);
        assert_eq!(area(&c, 1), (10, 100, 310, 162, 78));
        assert_eq!(c.texts.len(), 3, "с подсказкой — две строки текста");
    }

    #[test]
    fn toggle_shows_its_state() {
        let cv = Canvas::new(340, 80);
        let mut c = cv.ctx();
        // переключатель 44×24 у правого края строки: x 248..292, y 23..47; ручка слева (выкл.) или справа (вкл.)
        c.toggle(10.0, 10.0, 300.0, "Label", "", true, 77);
        assert_eq!(cv.px(256, 35), shown(accent()), "включён — залит цветом акцента");
        // в тёмной теме ручка тёмная: белая на оранжевом была плохо видна (контраст 2,96 при норме 3)
        assert_eq!(cv.px(280, 35), shown(knob_on()), "ручка справа");
        assert!(contrast_ratio(knob_on(), accent()) >= 3.0, "и заметна на цвете акцента");

        cv.clear();
        c.toggle(10.0, 10.0, 300.0, "Label", "", false, 77);
        assert_eq!(cv.px(276, 35), shown(card()), "выключен — заливки нет, виден фон строки");
        assert_eq!(cv.px(260, 35), shown(knob_off()), "ручка слева, серая");

        // идёт анимация включения и она только началась: по настройке уже «вкл.», а нарисовано ещё «выкл.»
        cv.clear();
        c.switch_anim = Some((77, 0.0, true));
        c.toggle(10.0, 10.0, 300.0, "Label", "", true, 77);
        assert_eq!(cv.px(260, 35), shown(knob_off()));
        // чужая анимация на этот переключатель не влияет
        cv.clear();
        c.switch_anim = Some((99, 0.0, true));
        c.toggle(10.0, 10.0, 300.0, "Label", "", true, 77);
        assert_eq!(cv.px(280, 35), shown(knob_on()));
    }

    #[test]
    fn button_width_follows_its_label_and_icon() {
        let cv = Canvas::new(400, 80);
        let mut c = cv.ctx();
        let text_w = c.text_w("Button", F::Body);
        let plain = c.btn(10.0, 10.0, "Button", 5, 0, None);
        assert_eq!(plain, text_w + 40.0);
        let with_icon = c.btn(10.0, 10.0, "Button", 6, 1, Some(Ic::Next));
        assert_eq!(with_icon, plain + 18.0 + 8.0, "значок 18 и отступ 8");
        assert!(c.btn(10.0, 10.0, "Longer button", 7, 2, None) > plain);
        assert_eq!(area(&c, 0), (10, 10, (10.0 + plain) as i32, 48, 5));
        assert_eq!(c.hits[1].1, 6);
        assert_eq!(c.texts.len(), 3);
    }

    #[test]
    fn button_kinds_have_their_colors() {
        let cv = Canvas::new(200, 60);
        let mut c = cv.ctx();
        // точка у левого края кнопки по высоте середины: там только заливка, без значка и букв
        for (kind, fill) in [(0, bg()), (1, accent()), (2, danger())] {
            cv.clear();
            c.btn(10.0, 10.0, "Button", 5, kind, None);
            assert_eq!(cv.px(18, 29), shown(fill), "вид {kind}");
        }
        // наведённая главная кнопка светлее
        cv.clear();
        (c.hover, c.hover_t) = (5, 1.0);
        c.btn(10.0, 10.0, "Button", 5, 1, None);
        assert_eq!(cv.px(18, 29), shown(accent_hover()));
    }

    #[test]
    fn chips_wrap_to_the_next_row() {
        let cv = Canvas::new(600, 200);
        let mut c = cv.ctx();
        let cw = c.text_w("Chip", F::Body) + 30.0;
        let items = vec![("Chip".to_string(), 11, true), ("Chip".to_string(), 12, false)];
        // места ровно на две — одна строка
        assert_eq!(c.chips(10.0, 10.0, cw * 2.0 + 8.0, &items), 10.0 + 32.0);
        assert_eq!((c.hits[0].0.top, c.hits[1].0.top), (10, 10));
        assert_eq!(c.hits[1].0.left, (10.0 + cw + 8.0) as i32);
        // на точку уже — вторая уходит на новую строку, к левому краю
        c.hits.clear();
        assert_eq!(c.chips(10.0, 10.0, cw * 2.0 + 7.0, &items), 10.0 + 32.0 + 8.0 + 32.0);
        assert_eq!((c.hits[1].0.left, c.hits[1].0.top), (10, 50));
        assert_eq!((c.hits[0].1, c.hits[1].1), (11, 12));
        // единственная «таблетка» шире колонки не переносится (и не зацикливает раскладку)
        c.hits.clear();
        assert_eq!(c.chips(10.0, 10.0, 5.0, &items[..1]), 42.0);
        // пусто — одна строка высоты и ни одной области
        c.hits.clear();
        assert_eq!(c.chips(10.0, 10.0, 300.0, &[]), 42.0);
        assert!(c.hits.is_empty());
    }

    #[test]
    fn chosen_chip_is_filled_with_the_accent() {
        let cv = Canvas::new(600, 60);
        let mut c = cv.ctx();
        let cw = c.text_w("Chip", F::Body) + 30.0;
        let items = vec![("Chip".to_string(), 11, true), ("Chip".to_string(), 12, false)];
        c.chips(10.0, 10.0, 500.0, &items);
        // точка у левого края «таблетки» по высоте середины — заливка без букв
        assert_eq!(cv.px(17, 26), shown(accent()), "выбранная");
        assert_eq!(cv.px((10.0 + cw + 8.0) as i32 + 7, 26), shown(card()), "обычная");
    }

    #[test]
    fn group_is_a_card_with_a_title_and_chips() {
        let cv = Canvas::new(400, 200);
        let mut c = cv.ctx();
        let items = vec![("One".to_string(), 21, false), ("Two".to_string(), 22, true)];
        // поле 18 + заголовок 32 + строка «таблеток» 32 + поле 18 + отступ 12
        assert_eq!(
            c.group(10.0, 10.0, 380.0, "Title", "", &items),
            10.0 + 18.0 + 32.0 + 32.0 + 18.0 + 12.0
        );
        assert_eq!(c.hits.iter().map(|h| h.1).collect::<Vec<_>>(), [21, 22]);
        assert_eq!(c.texts.len(), 3, "заголовок и две подписи");
        assert_eq!(c.hits[0].0.top, 10 + 18 + 32);
    }

    #[test]
    fn slider_reports_its_track_and_draws_the_knob() {
        let cv = Canvas::new(240, 60);
        let mut c = cv.ctx();
        c.slider(10.0, 10.0, 200.0, 0.5, 9);
        // дорожка короче области на радиус ручки с каждой стороны
        assert_eq!(c.slider_track, Some((20.0, 180.0)));
        assert_eq!(area(&c, 0), (10, 10, 210, 38, 9));
        assert_eq!(cv.px(110, 24), 0xFFFFFF, "ручка посередине");
        assert_eq!(cv.px(60, 24), shown(accent()), "слева от ручки дорожка заполнена");
        assert_eq!(cv.px(160, 24), shown(track()), "справа — пустая");
        assert!(contrast_ratio(track(), card()) >= 3.0, "и пустую часть дорожки видно на карточке");

        // значение за пределами 0..1 — ручка у края, а не за ним
        cv.clear();
        c.slider(10.0, 10.0, 200.0, 7.0, 9);
        assert_eq!(cv.px(200, 24), 0xFFFFFF);
        cv.clear();
        c.slider(10.0, 10.0, 200.0, -1.0, 9);
        assert_eq!(cv.px(20, 24), 0xFFFFFF);
    }

    #[test]
    fn slider_in_a_dry_run_does_not_report_a_track() {
        let cv = Canvas::new(240, 60);
        let mut c = cv.ctx();
        c.dry = true;
        c.slider(10.0, 10.0, 200.0, 0.5, 9);
        assert_eq!(c.slider_track, None, "дорожку запоминаем только от настоящего рисования");
        assert!(c.hits.is_empty());
    }

    #[test]
    fn position_grid_has_nine_cells_with_menu_ids() {
        let cv = Canvas::new(500, 160);
        let mut c = cv.ctx();
        assert_eq!(
            c.pos_grid(10.0, 10.0, 480.0, Position::Center, Command::Pos),
            10.0 + 32.0 * 3.0 + 24.0
        );
        assert_eq!(c.hits.len(), 9);
        let mut ids: Vec<usize> = c.hits.iter().map(|h| h.1).collect();
        // номер ячейки — это номер положения в общем списке POSITIONS (тот же, что в меню трея)
        assert_eq!(ids[0], 240 + POSITIONS.iter().position(|p| p.0 == Position::TopLeft).unwrap());
        assert_eq!(ids[4], 240 + POSITIONS.iter().position(|p| p.0 == Position::Center).unwrap());
        assert_eq!(ids[8], 240 + POSITIONS.iter().position(|p| p.0 == Position::BottomRight).unwrap());
        ids.sort();
        assert_eq!(ids, (240..249).collect::<Vec<_>>(), "каждому положению — ровно одна ячейка");
        // ячейки 54×32 с шагом 58 и 36; средняя — вторая в своём ряду
        assert_eq!(area(&c, 0), (18, 18, 72, 50, ids[5]));
        assert_eq!((c.hits[4].0.left, c.hits[4].0.top), (76, 54));
        assert_eq!(c.texts.len(), 1, "справа подпись выбранного положения");
        // выбранная ячейка — цвета акцента с точкой, заметной на нём; остальные — серые
        assert_eq!(cv.px(84, 60), shown(accent()));
        assert_eq!(cv.px(103, 70), shown(knob_on()));
        assert_eq!(cv.px(26, 24), shown(grid_cell()));
    }

    // Каждое положение подсвечивает ровно одну клетку — ту, что стоит в сетке на его месте.
    // (Неизвестного положения здесь быть не может: незнакомое слово из файла настроек уже прочитано
    // как одно из девяти — см. config::Position::from_loose_word.)
    #[test]
    fn position_grid_highlights_the_cell_of_the_current_position() {
        use crate::config::Edge;
        let n = |e: Edge| match e {
            Edge::Start => 0,
            Edge::Middle => 1,
            Edge::End => 2,
        };
        for &pos in Position::ALL {
            let cv = Canvas::new(500, 160);
            let mut c = cv.ctx();
            c.pos_grid(10.0, 10.0, 480.0, pos, Command::Pos);
            assert_eq!(c.hits.len(), 9);
            let lit: Vec<usize> = (0..9)
                .filter(|&k| cv.px(c.hits[k].0.left + 8, c.hits[k].0.top + 6) == shown(accent()))
                .collect();
            // клетки идут по рядам: ряд — место по вертикали, столбец — по горизонтали
            let (ex, ey) = pos.edges();
            assert_eq!(lit, [n(ey) * 3 + n(ex)], "{pos}");
            assert_eq!(c.texts.len(), 1, "{pos}: справа подпись выбранного положения");
        }
    }
}
