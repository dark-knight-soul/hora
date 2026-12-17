// Расстановка строк стиля: столбиком, «слева | полоска | справа» или под циферблатом.
// Всё считается в крупных точках (в SS раз больше обычных) — в них рисуется маска текста.
use super::fonts::Measured;
use super::styles::{Layout, Line};
use crate::config::{Edge, Position};
use windows_sys::Win32::Foundation::RECT;

/// Элемент раскладки с координатами (в крупных точках): строка текста, полоска-разделитель или циферблат.
pub(super) enum Item {
    Text { line: usize, x: i32, y: i32 },
    Bar(RECT),
    Dial { x: i32, y: i32, r: i32 },
}

/// Раскладывает строки столбиком; возвращает позиции, ширину и высоту (по заглавным буквам).
pub(super) fn stack(ms: &[Measured], lines: &[Line], base: usize, align: i32) -> (Vec<Item>, i32, i32) {
    let w = ms.iter().map(|m| m.width).max().unwrap_or(1);
    let mut items = Vec::new();
    let mut y = 0;
    for (i, m) in ms.iter().enumerate() {
        let cap_top = if i == 0 { lines[i].gap } else { y + lines[i].gap };
        let baseline = cap_top + m.cap;
        let x = match align {
            0 => 0,
            2 => w - m.width,
            _ => (w - m.width) / 2,
        };
        items.push(Item::Text {
            line: base + i,
            x,
            y: baseline - m.ascent,
        });
        y = baseline;
    }
    (items, w, y)
}

/// Выравнивание строк по положению часов: 0 — влево, 1 — по центру, 2 — вправо.
pub(super) fn align_of(pos: Position) -> i32 {
    match pos.edges().0 {
        Edge::Start => 0,
        Edge::Middle => 1,
        Edge::End => 2,
    }
}

/// Расставляет строки стиля: элементы с координатами, общая ширина и высота.
/// `ms` — замеры строк в том же порядке, что и Layout::lines().
pub(super) fn arrange(layout: &Layout, ms: &[Measured], align: i32) -> (Vec<Item>, i32, i32) {
    match layout {
        Layout::Stack(v) => stack(ms, v, 0, align),
        Layout::Split {
            left,
            right,
            bar_w,
            gap,
            top,
        } => {
            let (li, lw, lh) = stack(&ms[..left.len()], left, 0, 2);
            let (ri, rw, rh) = stack(&ms[left.len()..], right, left.len(), 0);
            let h = lh.max(rh);
            let mut items = Vec::new();
            let (ly, ry) = if *top { (0, 0) } else { ((h - lh) / 2, (h - rh) / 2) };
            let rx = lw + gap * 2 + bar_w;
            for it in li {
                if let Item::Text { line, x, y } = it {
                    items.push(Item::Text { line, x, y: y + ly });
                }
            }
            let bar_h = (h as f32 * 1.0) as i32;
            items.push(Item::Bar(RECT {
                left: lw + gap,
                top: (h - bar_h) / 2,
                right: lw + gap + bar_w,
                bottom: (h - bar_h) / 2 + bar_h,
            }));
            for it in ri {
                if let Item::Text { line, x, y } = it {
                    items.push(Item::Text {
                        line,
                        x: x + rx,
                        y: y + ry,
                    });
                }
            }
            (items, rx + rw, h)
        }
        Layout::Dial { r, gap, lines } => {
            let (li, lw, lh) = stack(ms, lines, 0, 1);
            let w = lw.max(r * 2);
            let mut items = vec![Item::Dial {
                x: (w - r * 2) / 2,
                y: 0,
                r: *r,
            }];
            for it in li {
                if let Item::Text { line, x, y } = it {
                    items.push(Item::Text {
                        line,
                        x: x + (w - lw) / 2,
                        y: y + r * 2 + gap,
                    });
                }
            }
            (items, w, r * 2 + gap + lh)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::styles::line;
    use super::*;

    /// Замер без настоящего шрифта: только числа.
    fn m(width: i32, cap: i32, ascent: i32) -> Measured {
        Measured {
            font: std::ptr::null_mut(),
            width,
            ascent,
            height: ascent + 5,
            cap,
        }
    }

    fn ln(gap: i32) -> Line {
        line("x", "f".into(), 10, 400, 0.0, gap)
    }

    /// Элемент в виде чисел: (вид, номер строки или 0, x, y, правый край или радиус, низ).
    fn flat(it: &Item) -> (char, i32, i32, i32, i32, i32) {
        match it {
            Item::Text { line, x, y } => ('T', *line as i32, *x, *y, 0, 0),
            Item::Bar(r) => ('B', 0, r.left, r.top, r.right, r.bottom),
            Item::Dial { x, y, r } => ('D', 0, *x, *y, *r, 0),
        }
    }

    #[test]
    fn align_from_position() {
        use Position::*;
        for (pos, want) in [
            (Left, 0),
            (TopLeft, 0),
            (BottomLeft, 0),
            (Right, 2),
            (TopRight, 2),
            (BottomRight, 2),
        ] {
            assert_eq!(align_of(pos), want, "{pos}");
        }
        for pos in [Center, Top, Bottom] {
            assert_eq!(align_of(pos), 1, "{pos}");
        }
    }

    // строки ставятся по высоте ЗАГЛАВНЫХ букв: верх заглавных второй строки = низ первой + отступ
    #[test]
    fn stack_by_cap_height() {
        let ms = [m(100, 40, 50), m(60, 20, 25)];
        let lines = [ln(0), ln(10)];
        let (items, w, h) = stack(&ms, &lines, 0, 1);
        assert_eq!((w, h), (100, 70));
        // y — верх ячейки шрифта: базовая линия минус подъём (у первой строки он выше нуля)
        assert_eq!(
            items.iter().map(flat).collect::<Vec<_>>(),
            [('T', 0, 0, -10, 0, 0), ('T', 1, 20, 45, 0, 0)]
        );
        let x_of = |align: i32| flat(&stack(&ms, &lines, 0, align).0[1]).2;
        assert_eq!((x_of(0), x_of(1), x_of(2)), (0, 20, 40));
        // номера строк можно сдвинуть (правая колонка идёт после левой)
        assert_eq!(flat(&stack(&ms, &lines, 5, 1).0[1]).1, 6);
    }

    #[test]
    fn stack_of_nothing() {
        let (items, w, h) = stack(&[], &[], 0, 1);
        assert_eq!((items.len(), w, h), (0, 1, 0));
    }

    #[test]
    fn split_puts_bar_between_columns() {
        let ms = [m(100, 40, 50), m(60, 20, 25), m(80, 20, 25)];
        let layout = Layout::Split {
            left: vec![ln(0)],
            right: vec![ln(0), ln(10)],
            bar_w: 4,
            gap: 10,
            top: false,
        };
        let (items, w, h) = arrange(&layout, &ms, 1);
        // слева 100, отступ 10, полоска 4, отступ 10, справа 80; высота — по более высокой колонке
        assert_eq!((w, h), (204, 50));
        assert_eq!(
            items.iter().map(flat).collect::<Vec<_>>(),
            [
                ('T', 0, 0, -5, 0, 0),     // левая колонка ниже правой — по центру высоты (сдвиг 5)
                ('B', 0, 110, 0, 114, 50), // полоска на всю высоту
                ('T', 1, 124, -5, 0, 0),
                ('T', 2, 124, 25, 0, 0),
            ]
        );
        // левая колонка прижата к полоске: при более узкой строке её x растёт
        let narrow = [m(100, 40, 50), m(60, 20, 25), m(80, 20, 25)];
        let two_left = Layout::Split {
            left: vec![ln(0), ln(0)],
            right: vec![ln(0)],
            bar_w: 4,
            gap: 10,
            top: false,
        };
        let (items, _, _) = arrange(&two_left, &narrow, 1);
        assert_eq!(flat(&items[1]).2, 40, "строка 60 в колонке 100 — вправо на 40");
    }

    // погода: колонки выравниваются по верху, а не по центру
    #[test]
    fn split_top_aligned() {
        let ms = [m(100, 40, 50), m(60, 20, 25), m(80, 20, 25)];
        let layout = Layout::Split {
            left: vec![ln(0)],
            right: vec![ln(0), ln(10)],
            bar_w: 0,
            gap: 10,
            top: true,
        };
        let (items, w, _) = arrange(&layout, &ms, 1);
        assert_eq!(w, 200);
        assert_eq!(flat(&items[0]), ('T', 0, 0, -10, 0, 0));
    }

    #[test]
    fn dial_above_lines() {
        let layout = Layout::Dial {
            r: 50,
            gap: 10,
            lines: vec![ln(0)],
        };
        let (items, w, h) = arrange(&layout, &[m(60, 20, 25)], 1);
        // круг 100×100, под ним через 10 — строка высотой 20
        assert_eq!((w, h), (100, 130));
        assert_eq!(
            items.iter().map(flat).collect::<Vec<_>>(),
            [('D', 0, 0, 0, 50, 0), ('T', 0, 20, 105, 0, 0)]
        );
        // подпись шире круга — круг встаёт по центру подписи
        let (items, w, _) = arrange(&layout, &[m(160, 20, 25)], 1);
        assert_eq!((w, flat(&items[0]).2, flat(&items[1]).2), (160, 30, 0));
    }
}
