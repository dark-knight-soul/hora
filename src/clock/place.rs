// Где поставить часы (и виджет погоды) на мониторе: положение из настроек + сдвиг в процентах.
use super::compose::Frame;
use crate::config::{Config, Edge, Position};
use windows_sys::Win32::Foundation::RECT;

/// Где поставить картинку часов (левый верхний угол всего кадра с тенью) — по видимому тексту,
/// внутри рабочей области монитора `work`; `area` — размеры монитора.
pub fn place(cfg: &Config, fr: &Frame, area: (i32, i32), work: RECT) -> (i32, i32) {
    place_at(fr, area, work, cfg.position, cfg.offset_x, cfg.offset_y)
}

/// То же для произвольного положения (виджет погоды ставится отдельно от часов).
pub fn place_at(fr: &Frame, area: (i32, i32), work: RECT, position: Position, offset_x: i32, offset_y: i32) -> (i32, i32) {
    place_rects(fr.text, fr.all, area, work, position, (offset_x, offset_y))
}

/// Расчёт места без самого кадра: `text` и `all` — прямоугольники видимого текста и всего кадра
/// (внутри картинки кадра), `offset` — сдвиг в процентах ширины и высоты монитора.
/// Положение выравнивается по тексту, а возвращается угол всего кадра (с тенью).
fn place_rects(text: RECT, all: RECT, area: (i32, i32), work: RECT, position: Position, offset: (i32, i32)) -> (i32, i32) {
    let tw = text.right - text.left;
    let th = text.bottom - text.top;
    let (ww, wh) = (work.right - work.left, work.bottom - work.top);
    let margin = (area.1 as f32 * 0.07) as i32;
    let (px, py) = position.edges();
    let mut x = match px {
        Edge::Start => work.left + margin,
        Edge::End => work.right - margin - tw,
        Edge::Middle => work.left + (ww - tw) / 2,
    };
    let mut y = match py {
        Edge::Start => work.top + margin,
        Edge::End => work.bottom - margin - th,
        Edge::Middle => work.top + (wh - th) / 2,
    };
    x += offset.0 * area.0 / 100 - (text.left - all.left);
    y += offset.1 * area.1 / 100 - (text.top - all.top);
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::super::compose::test_frame;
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
    // монитор слева от основного, снизу панель задач в 40 точек
    const WORK: RECT = RECT {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1040,
    };
    const AREA: (i32, i32) = (1920, 1080);

    fn at(position: Position, offset: (i32, i32)) -> (i32, i32) {
        place_rects(TEXT, ALL, AREA, WORK, position, offset)
    }

    /// Где в итоге окажется видимый текст (левый верхний угол).
    fn text_at(position: Position) -> (i32, i32) {
        let (x, y) = at(position, (0, 0));
        (x + TEXT.left - ALL.left, y + TEXT.top - ALL.top)
    }

    #[test]
    fn nine_positions() {
        // текст 40×20; поле от края — 7% высоты монитора (75 точек)
        assert_eq!(at(Position::Center, (0, 0)), (-986, 505));
        assert_eq!(at(Position::Top, (0, 0)), (-986, 70));
        assert_eq!(at(Position::Bottom, (0, 0)), (-986, 940));
        assert_eq!(at(Position::Left, (0, 0)), (-1851, 505));
        assert_eq!(at(Position::Right, (0, 0)), (-121, 505));
        assert_eq!(at(Position::TopLeft, (0, 0)), (-1851, 70));
        assert_eq!(at(Position::TopRight, (0, 0)), (-121, 70));
        assert_eq!(at(Position::BottomLeft, (0, 0)), (-1851, 940));
        assert_eq!(at(Position::BottomRight, (0, 0)), (-121, 940));
        // непонятное слово в файле настроек — по центру (как его читают — см. Position::from_loose_word)
        assert_eq!(at(Position::default(), (0, 0)), (-986, 505));
    }

    // выравнивается видимый текст, а не кадр с тенью: поля считаются от текста
    #[test]
    fn aligned_by_text_not_shadow() {
        assert_eq!(text_at(Position::TopLeft), (-1920 + 75, 75));
        // справа и снизу: край текста отстоит от края рабочей области на то же поле
        let (x, y) = text_at(Position::BottomRight);
        assert_eq!((x + 40, y + 20), (-75, 1040 - 75));
        // центр: текст ровно посередине рабочей области
        assert_eq!(text_at(Position::Center), (-1920 + (1920 - 40) / 2, (1040 - 20) / 2));
    }

    // сдвиг — в процентах размеров монитора: 7% от 1920 = 134, −13% от 1080 = −140
    #[test]
    fn offset_in_percent() {
        for &p in Position::ALL {
            let (a, b) = (at(p, (0, 0)), at(p, (7, -13)));
            assert_eq!((b.0 - a.0, b.1 - a.1), (134, -140), "{p}");
        }
        assert_eq!(at(Position::Center, (7, -13)), (-852, 365));
        assert_eq!(at(Position::TopRight, (7, -13)), (13, -70));
    }

    #[test]
    fn place_uses_frame_and_settings() {
        let fr = test_frame(64, 40, TEXT, ALL, |_, _| 0);
        assert_eq!(place_at(&fr, AREA, WORK, Position::BottomLeft, 0, 0), (-1851, 940));
        assert_eq!(place_at(&fr, AREA, WORK, Position::Right, 7, -13), (13, 365));
        let cfg = Config {
            position: Position::Top,
            offset_x: 7,
            offset_y: -13,
            ..Config::default()
        };
        assert_eq!(place(&cfg, &fr, AREA, WORK), (-852, -70));
    }
}
