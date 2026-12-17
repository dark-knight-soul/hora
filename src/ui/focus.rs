// Фокус клавиатуры в окне настроек — чистая логика, без окон и рисования.
// На вход — список «остановок» кадра (всё, что можно нажать, вместе с тем, что сейчас за краем окна),
// элемент в фокусе и клавиша; на выход — что сделать: перейти на другой элемент, нажать, сдвинуть
// ползунок, прокрутить, сменить раздел или закрыть окно. Выполняет это уже keys.rs.
//
// Правила — как принято в Windows:
//   Tab ходит по «остановкам Tab»: отдельный элемент (кнопка, переключатель, ползунок, поле города)
//   или целая группа вариантов (список разделов, ряд «таблеток», кружки цветов, сетка положений);
//   внутри группы ходят стрелки. Так до любой настройки — несколько нажатий, а не полсотни.
use super::{CITY_EDIT, CITY_PICK, PAGES, SLIDER_PLATE};
use windows_sys::Win32::Foundation::RECT;

/// Место, где может стоять фокус: область элемента в кадре и что о нём нужно знать для клавиатуры.
#[derive(Clone, Copy)]
pub(super) struct Stop {
    pub(super) r: RECT,
    pub(super) id: usize,
    pub(super) group: u32,   // номер группы вариантов в кадре; 0 — элемент сам по себе
    pub(super) grid: bool,   // группа — строгая сетка: стрелка у края ряда на следующий ряд не переходит
    pub(super) on: bool,     // выбранный вариант: на него встаёт Tab, входя в группу
    pub(super) pinned: bool, // не прокручивается (боковое меню)
    pub(super) rad: f32,     // скругление углов — для рамки фокуса; меньше нуля — «таблетка»
}

/// Клавиша, уже без подробностей Windows (Shift и Ctrl учтены в самом варианте).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Tab,
    BackTab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Press, // Enter или пробел
    Escape,
    NextPage, // Ctrl+Tab, Ctrl+PgDn
    PrevPage, // Ctrl+Shift+Tab, Ctrl+PgUp
}

/// Прокрутка содержимого с клавиатуры.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Scroll {
    Line(i32),   // на «строку»: -1 вверх, 1 вниз
    Screen(i32), // почти на высоту окна
    Top,
    Bottom,
}

/// Что сделать в ответ на клавишу.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Nothing,
    Focus(usize), // перевести фокус на элемент с этим номером
    Press(usize), // нажать элемент — то же, что щелчок мышью
    Slider(u32),  // новое значение ползунка (прозрачность подложки, 0..90)
    Scroll(Scroll),
    Page(usize), // открыть раздел
    Close,       // закрыть окно
}

/// Ряды: номера остановок из `idx`, собранные по строкам сверху вниз, в строке — слева направо.
/// Элемент попадает в ряд, если начинается выше середины первого элемента этого ряда: так в один
/// ряд ложатся соседи разной высоты (поле города 40 точек и кнопка «Найти» 38).
fn rows(stops: &[Stop], idx: &[usize]) -> Vec<Vec<usize>> {
    let mut sorted = idx.to_vec();
    sorted.sort_by_key(|&i| (stops[i].r.top, stops[i].r.left));
    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in sorted {
        let same_row = rows.last().is_some_and(|row| {
            let first = stops[row[0]].r;
            stops[i].r.top < (first.top + first.bottom) / 2
        });
        match rows.last_mut() {
            Some(row) if same_row => row.push(i),
            _ => rows.push(vec![i]),
        }
    }
    for row in &mut rows {
        row.sort_by_key(|&i| stops[i].r.left);
    }
    rows
}

/// Остановки Tab в порядке обхода: сначала боковое меню, потом содержимое — сверху вниз, слева
/// направо. Каждая — список номеров остановок: один элемент или все варианты группы (по порядку чтения).
/// Порядок считается по месту на экране, а не по порядку рисования: кнопки на миниатюрах обоев
/// рисуются последними, а стоят в самом верху раздела.
fn units(stops: &[Stop]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    for pinned in [true, false] {
        let layer: Vec<usize> = (0..stops.len()).filter(|&i| stops[i].pinned == pinned).collect();
        for i in rows(stops, &layer).into_iter().flatten() {
            let g = stops[i].group;
            match out.iter_mut().find(|u| g != 0 && stops[u[0]].group == g) {
                Some(unit) => unit.push(i),
                None => out.push(vec![i]),
            }
        }
    }
    out
}

/// На какой элемент встать, входя в остановку Tab: на выбранный вариант группы, а нет его — на первый.
fn entry(stops: &[Stop], unit: &[usize]) -> usize {
    let i = unit.iter().copied().find(|&i| stops[i].on).unwrap_or(unit[0]);
    stops[i].id
}

/// Все элементы в порядке обхода клавиатурой (Tab между остановками, стрелки внутри групп).
#[cfg(test)]
pub(super) fn walk_order(stops: &[Stop]) -> Vec<usize> {
    units(stops).into_iter().flatten().map(|i| stops[i].id).collect()
}

/// Tab (или Shift+Tab, если back): следующая остановка по кругу. Фокуса ещё нет (или его элемент
/// пропал) — первая остановка, для Shift+Tab — последняя. None — остановок нет вовсе.
fn tab(stops: &[Stop], focus: usize, back: bool) -> Option<usize> {
    let units = units(stops);
    let n = units.len();
    if n == 0 {
        return None;
    }
    let cur = units.iter().position(|u| u.iter().any(|&i| stops[i].id == focus && focus != 0));
    let next = match cur {
        Some(k) if back => (k + n - 1) % n,
        Some(k) => (k + 1) % n,
        None if back => n - 1,
        None => 0,
    };
    // остановка всего одна и фокус уже в ней — остаёмся на своём варианте, а не прыгаем на выбранный
    if cur == Some(next) {
        return Some(focus);
    }
    Some(entry(stops, &units[next]))
}

/// Стрелка внутри группы: номер элемента, на который перейти, или None — дальше некуда.
fn arrow_in_group(stops: &[Stop], cur: usize, key: Key) -> Option<usize> {
    let g = stops[cur].group;
    let members: Vec<usize> = (0..stops.len())
        .filter(|&i| stops[i].group == g && stops[i].pinned == stops[cur].pinned)
        .collect();
    let rows = rows(stops, &members);
    let (ri, ci) = rows
        .iter()
        .enumerate()
        .find_map(|(ri, row)| row.iter().position(|&i| i == cur).map(|ci| (ri, ci)))?;
    let grid = stops[cur].grid;
    // в соседнем ряду — тот, что ближе всего по горизонтали (ряды «таблеток» разной длины)
    let nearest = |row: &Vec<usize>| -> Option<usize> {
        let cx = stops[cur].r.left + stops[cur].r.right;
        row.iter().copied().min_by_key(|&i| (stops[i].r.left + stops[i].r.right - cx).abs())
    };
    let to = match key {
        Key::Right if ci + 1 < rows[ri].len() => Some(rows[ri][ci + 1]),
        // ряд кончился: «таблетки» читаются как текст — дальше первая в следующем ряду
        Key::Right if !grid => rows.get(ri + 1).map(|row| row[0]),
        Key::Left if ci > 0 => Some(rows[ri][ci - 1]),
        Key::Left if !grid && ri > 0 => rows[ri - 1].last().copied(),
        Key::Down => rows.get(ri + 1).and_then(nearest),
        Key::Up if ri > 0 => nearest(&rows[ri - 1]),
        Key::Home => rows.first().map(|row| row[0]),
        Key::End => rows.last().and_then(|row| row.last().copied()),
        _ => None,
    };
    to.filter(|&i| i != cur).map(|i| stops[i].id)
}

/// Новое значение ползунка прозрачности (0..90, шаг 5) после клавиши; None — клавиша не про ползунок.
/// Значение «между шагами» (вписано руками в config.ini) первая же стрелка ставит на ближайший шаг.
fn slider_key(transp: u32, key: Key) -> Option<u32> {
    let t = transp.min(90);
    Some(match key {
        Key::Right | Key::Up => ((t / 5 + 1) * 5).min(90),
        Key::Left | Key::Down => (t.div_ceil(5).max(1) - 1) * 5,
        Key::Home => 0,
        Key::End => 90,
        _ => return None,
    })
}

/// Главное: что сделать по клавише. `stops` — остановки последнего кадра, `focus` — номер элемента
/// в фокусе (0 — фокуса нет), `page` — открытый раздел, `transp` — текущая прозрачность подложки.
pub(super) fn on_key(stops: &[Stop], focus: usize, key: Key, page: usize, transp: u32) -> Act {
    let n = PAGES.len();
    match key {
        Key::Escape => return Act::Close,
        Key::NextPage => return Act::Page((page + 1) % n),
        Key::PrevPage => return Act::Page((page + n - 1) % n),
        Key::PageUp => return Act::Scroll(Scroll::Screen(-1)),
        Key::PageDown => return Act::Scroll(Scroll::Screen(1)),
        Key::Tab | Key::BackTab => return tab(stops, focus, key == Key::BackTab).map_or(Act::Nothing, Act::Focus),
        _ => {}
    }
    // стрелки там, где их некому принять, прокручивают содержимое — как в браузере
    let scroll = match key {
        Key::Up => Act::Scroll(Scroll::Line(-1)),
        Key::Down => Act::Scroll(Scroll::Line(1)),
        Key::Home => Act::Scroll(Scroll::Top),
        Key::End => Act::Scroll(Scroll::Bottom),
        _ => Act::Nothing,
    };
    let Some(cur) = stops.iter().position(|s| s.id == focus && focus != 0) else {
        return scroll; // фокуса нет: нажимать нечего
    };
    if focus == SLIDER_PLATE {
        return match slider_key(transp, key) {
            Some(v) if v != transp => Act::Slider(v),
            _ => Act::Nothing,
        };
    }
    if focus == CITY_EDIT {
        // стрелки, Home и End в поле двигают курсор по тексту; вниз — к найденным городам
        let first_city = stops.iter().find(|s| s.id == CITY_PICK).map(|s| s.id);
        return match (key, first_city) {
            (Key::Down, Some(id)) => Act::Focus(id),
            (Key::Press, _) => Act::Press(focus),
            _ => Act::Nothing,
        };
    }
    if key == Key::Press {
        return Act::Press(focus);
    }
    if stops[cur].group != 0 {
        if let Some(id) = arrow_in_group(stops, cur, key) {
            return Act::Focus(id);
        }
        // из верхнего ряда найденных городов стрелка вверх возвращает в поле ввода
        let city = (CITY_PICK..CITY_PICK + 10).contains(&focus);
        if city && key == Key::Up && stops.iter().any(|s| s.id == CITY_EDIT) {
            return Act::Focus(CITY_EDIT);
        }
        return Act::Nothing; // край группы: стоим на месте, как в обычном списке
    }
    scroll
}

/// Где элемент `focus` стоял в прошлом кадре (`old` — его остановки) — в координатах нового кадра:
/// содержимое с тех пор уехало вверх на `moved_by` точек (боковое меню не прокручивается).
/// None — в прошлом кадре такого элемента не было.
pub(super) fn was_at(old: &[Stop], focus: usize, moved_by: i32) -> Option<(RECT, bool)> {
    let s = old.iter().find(|s| s.id == focus)?;
    let dy = if s.pinned { 0 } else { -moved_by };
    let r = RECT {
        top: s.r.top + dy,
        bottom: s.r.bottom + dy,
        ..s.r
    };
    Some((r, s.pinned))
}

/// Элемент в фокусе после того, как кадр собрал остановки заново. Элемент на месте — он же (фокус
/// помнит номер команды, а не место в списке). Пропал — ближайший к прежнему месту `was` (область
/// в координатах нового кадра и «из бокового меню ли») в том же слое; места не знаем — `fallback`
/// (строка открытого раздела в меню), а нет и её — первый по порядку обхода.
pub(super) fn resolve(stops: &[Stop], focus: usize, was: Option<(RECT, bool)>, fallback: usize) -> usize {
    if focus == 0 || stops.is_empty() || stops.iter().any(|s| s.id == focus) {
        return focus; // пустой список — кадр без содержимого: помним прежний, он ещё вернётся
    }
    if let Some((r, pinned)) = was {
        // сначала зазор между областями (0 — соприкасаются), при равенстве — расстояние между центрами
        let far = |s: &Stop| -> (i64, i64) {
            let gap = |a0: i32, a1: i32, b0: i32, b1: i32| (b0 - a1).max(a0 - b1).max(0) as i64;
            let (gx, gy) = (gap(s.r.left, s.r.right, r.left, r.right), gap(s.r.top, s.r.bottom, r.top, r.bottom));
            let cx = (s.r.left + s.r.right - r.left - r.right) as i64;
            let cy = (s.r.top + s.r.bottom - r.top - r.bottom) as i64;
            (gx * gx + gy * gy, cx * cx + cy * cy)
        };
        if let Some(s) = stops.iter().filter(|s| s.pinned == pinned).min_by_key(|s| far(s)) {
            return s.id;
        }
    }
    if stops.iter().any(|s| s.id == fallback) {
        return fallback;
    }
    units(stops).first().map_or(0, |u| entry(stops, u))
}

/// Цель прокрутки, при которой область top..bottom видна целиком с полем `margin` от краёв окна.
/// Область задана в координатах кадра, нарисованного со сдвигом `shift`; `target` — нынешняя цель
/// прокрутки, `view` — высота окна, `max` — предел прокрутки. Уже видна — цель не меняется.
pub(super) fn reveal(top: f32, bottom: f32, shift: f32, target: f32, view: f32, max: f32, margin: f32) -> f32 {
    let (a, b) = (top + shift, bottom + shift); // место в самом содержимом
    let mut t = target;
    if b - t > view - margin {
        t = b - (view - margin);
    }
    // верх важнее: если элемент выше окна и целиком не помещается, показываем его начало
    if a - t < margin {
        t = a - margin;
    }
    t.clamp(0.0, max.max(0.0))
}

/// Новая цель прокрутки после клавиши: `target` — нынешняя, `view` — высота окна, `max` — предел,
/// `s` — масштаб окна.
pub(super) fn scrolled(target: f32, how: Scroll, view: f32, max: f32, s: f32) -> f32 {
    let t = match how {
        Scroll::Line(n) => target + n as f32 * 60.0 * s,
        // чуть меньше высоты окна: нижняя строка остаётся на виду — глазу есть за что зацепиться
        Scroll::Screen(n) => target + n as f32 * (view - 80.0 * s).max(view * 0.5),
        Scroll::Top => 0.0,
        Scroll::Bottom => max,
    };
    t.clamp(0.0, max.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::super::{CITY_SEARCH, NAV};
    use super::*;

    /// Отдельный элемент: кнопка или переключатель.
    fn one(id: usize, x: i32, y: i32, w: i32, h: i32) -> Stop {
        Stop {
            r: RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            },
            id,
            group: 0,
            grid: false,
            on: false,
            pinned: false,
            rad: -1.0,
        }
    }

    /// Вариант из группы g («таблетка»).
    fn opt(g: u32, id: usize, x: i32, y: i32, on: bool) -> Stop {
        Stop {
            group: g,
            on,
            ..one(id, x, y, 60, 32)
        }
    }

    /// Боковое меню: восемь строк одна под другой, выбран раздел `page`.
    fn nav(page: usize) -> Vec<Stop> {
        (0..PAGES.len())
            .map(|i| Stop {
                group: 1,
                grid: true,
                on: i == page,
                pinned: true,
                ..one(NAV + i, 12, 84 + i as i32 * 46, 196, 42)
            })
            .collect()
    }

    /// Сетка 3×3 (группа g): номера 240..248 по рядам, выбрана середина.
    fn grid(g: u32, x: i32, y: i32) -> Vec<Stop> {
        (0..9)
            .map(|k| Stop {
                group: g,
                grid: true,
                on: k == 4,
                rad: 9.0,
                ..one(240 + k, x + (k % 3) as i32 * 58, y + (k / 3) as i32 * 36, 54, 32)
            })
            .collect()
    }

    /// Раздел для проверок: меню, переключатель 10, два ряда «таблеток» (20..24, выбрана 22),
    /// две кнопки в ряд (30, 31), сетка 3×3 и ползунок.
    fn page() -> Vec<Stop> {
        let mut v = nav(2);
        v.push(one(10, 252, 100, 676, 62));
        v.extend([
            opt(2, 20, 270, 200, false),
            opt(2, 21, 340, 200, false),
            opt(2, 22, 410, 200, true),
            opt(2, 23, 270, 240, false),
            opt(2, 24, 340, 240, false),
        ]);
        v.extend([one(30, 270, 300, 120, 38), one(31, 400, 300, 90, 38)]);
        v.extend(grid(3, 270, 360));
        v.push(one(SLIDER_PLATE, 270, 500, 640, 28));
        v
    }

    fn key(stops: &[Stop], focus: usize, k: Key) -> Act {
        on_key(stops, focus, k, 2, 45)
    }

    /// Жмёт Tab (или Shift+Tab), пока фокус не вернётся к началу; возвращает пройденный путь.
    fn tab_trip(stops: &[Stop], back: bool) -> Vec<usize> {
        let k = if back { Key::BackTab } else { Key::Tab };
        let mut path = Vec::new();
        let mut focus = 0;
        for _ in 0..200 {
            let Act::Focus(id) = key(stops, focus, k) else {
                panic!("Tab никуда не привёл с элемента {focus}")
            };
            if path.first() == Some(&id) {
                return path;
            }
            path.push(id);
            focus = id;
        }
        panic!("Tab не вернулся к началу: {path:?}");
    }

    #[test]
    fn tab_walks_menu_first_then_content_and_wraps_around() {
        let stops = page();
        // группа — одна остановка: Tab встаёт на выбранный вариант (раздел 2, «таблетка» 22, середина сетки)
        let forward = tab_trip(&stops, false);
        assert_eq!(forward, [NAV + 2, 10, 22, 30, 31, 244, SLIDER_PLATE]);
        // Shift+Tab — тот же круг в обратную сторону, начиная с конца
        let back = tab_trip(&stops, true);
        assert_eq!(back, [SLIDER_PLATE, 244, 31, 30, 22, 10, NAV + 2]);
        // с последнего — на первый и обратно
        assert_eq!(key(&stops, SLIDER_PLATE, Key::Tab), Act::Focus(NAV + 2));
        assert_eq!(key(&stops, NAV + 2, Key::BackTab), Act::Focus(SLIDER_PLATE));
        // из середины группы Tab уходит дальше, а не на соседний вариант
        assert_eq!(key(&stops, 20, Key::Tab), Act::Focus(30));
        assert_eq!(key(&stops, 24, Key::BackTab), Act::Focus(10));
        assert_eq!(key(&stops, NAV + 7, Key::Tab), Act::Focus(10));
    }

    #[test]
    fn tab_order_follows_the_screen_not_the_drawing_order() {
        // кнопки на миниатюре нарисованы последними, а стоят выше всех; поле города нарисовано
        // раньше кнопки «Найти» и чуть ниже её верхнего края — но это один ряд, и поле в нём левее
        let stops = [
            one(30, 270, 300, 120, 38),
            one(CITY_SEARCH, 600, 201, 90, 38),
            one(CITY_EDIT, 270, 200, 320, 40),
            one(31, 400, 300, 90, 38),
            one(50, 500, 60, 30, 30),
            one(51, 536, 60, 30, 30),
        ];
        assert_eq!(walk_order(&stops), [50, 51, CITY_EDIT, CITY_SEARCH, 30, 31]);
        assert_eq!(tab_trip(&stops, false), [50, 51, CITY_EDIT, CITY_SEARCH, 30, 31]);
    }

    #[test]
    fn group_without_a_chosen_option_is_entered_at_its_first() {
        let stops = [one(10, 252, 100, 300, 50), opt(2, 21, 340, 200, false), opt(2, 20, 270, 200, false)];
        assert_eq!(
            key(&stops, 10, Key::Tab),
            Act::Focus(20),
            "первый — по месту на экране, а не по порядку рисования"
        );
        // отмечено несколько (темы картинок) — встаём на первый из отмеченных
        let many = [opt(2, 20, 270, 200, false), opt(2, 21, 340, 200, true), opt(2, 22, 410, 200, true)];
        assert_eq!(key(&many, 0, Key::Tab), Act::Focus(21));
    }

    #[test]
    fn empty_list_and_a_single_stop() {
        for k in [Key::Tab, Key::BackTab, Key::Left, Key::Right, Key::Press] {
            assert_eq!(key(&[], 0, k), Act::Nothing, "{k:?}");
            assert_eq!(key(&[], 77, k), Act::Nothing, "{k:?}: фокус помнит элемент, которого нет");
        }
        // единственная остановка: Tab остаётся на ней же — и на том же варианте, а не на выбранном
        let lone = [one(10, 0, 0, 50, 20)];
        assert_eq!(key(&lone, 0, Key::Tab), Act::Focus(10));
        assert_eq!(key(&lone, 10, Key::Tab), Act::Focus(10));
        assert_eq!(key(&lone, 10, Key::BackTab), Act::Focus(10));
        let only_group = [opt(2, 20, 0, 0, true), opt(2, 21, 70, 0, false)];
        assert_eq!(key(&only_group, 21, Key::Tab), Act::Focus(21));
        // фокус на элементе, которого в кадре нет, — как будто фокуса нет
        assert_eq!(key(&lone, 99, Key::Tab), Act::Focus(10));
        assert_eq!(key(&lone, 99, Key::Press), Act::Nothing);
    }

    #[test]
    fn arrows_in_the_section_list_go_up_and_down_only() {
        let stops = page();
        assert_eq!(key(&stops, NAV + 2, Key::Down), Act::Focus(NAV + 3));
        assert_eq!(key(&stops, NAV + 2, Key::Up), Act::Focus(NAV + 1));
        assert_eq!(key(&stops, NAV, Key::Up), Act::Nothing, "выше первого раздела некуда");
        assert_eq!(key(&stops, NAV + 7, Key::Down), Act::Nothing, "ниже последнего — тоже");
        assert_eq!(key(&stops, NAV + 2, Key::Left), Act::Nothing);
        assert_eq!(
            key(&stops, NAV + 2, Key::Right),
            Act::Nothing,
            "вправо из меню стрелка не уводит — для этого Tab"
        );
        assert_eq!(key(&stops, NAV + 5, Key::Home), Act::Focus(NAV));
        assert_eq!(key(&stops, NAV + 5, Key::End), Act::Focus(NAV + 7));
        // стрелка только переводит фокус; раздел открывает Enter или пробел
        assert_eq!(key(&stops, NAV + 3, Key::Press), Act::Press(NAV + 3));
    }

    #[test]
    fn arrows_in_the_position_grid_stop_at_its_edges() {
        let stops = page();
        // середина (244): во все четыре стороны
        assert_eq!(key(&stops, 244, Key::Left), Act::Focus(243));
        assert_eq!(key(&stops, 244, Key::Right), Act::Focus(245));
        assert_eq!(key(&stops, 244, Key::Up), Act::Focus(241));
        assert_eq!(key(&stops, 244, Key::Down), Act::Focus(247));
        // углы: за край сетки фокус не выходит и на соседний ряд не перескакивает
        assert_eq!(key(&stops, 240, Key::Left), Act::Nothing);
        assert_eq!(key(&stops, 240, Key::Up), Act::Nothing);
        assert_eq!(
            key(&stops, 242, Key::Right),
            Act::Nothing,
            "конец ряда сетки — не начало следующего"
        );
        assert_eq!(key(&stops, 243, Key::Left), Act::Nothing);
        assert_eq!(key(&stops, 248, Key::Right), Act::Nothing);
        assert_eq!(key(&stops, 248, Key::Down), Act::Nothing);
        assert_eq!(key(&stops, 246, Key::Up), Act::Focus(243));
        assert_eq!(key(&stops, 244, Key::Home), Act::Focus(240));
        assert_eq!(key(&stops, 244, Key::End), Act::Focus(248));
        assert_eq!(key(&stops, 246, Key::Press), Act::Press(246));
    }

    #[test]
    fn arrows_in_rows_of_options_read_like_text() {
        let stops = page();
        assert_eq!(key(&stops, 20, Key::Right), Act::Focus(21));
        assert_eq!(
            key(&stops, 22, Key::Right),
            Act::Focus(23),
            "ряд кончился — первая «таблетка» следующего"
        );
        assert_eq!(key(&stops, 23, Key::Left), Act::Focus(22), "и обратно — последняя предыдущего");
        assert_eq!(key(&stops, 20, Key::Left), Act::Nothing);
        assert_eq!(key(&stops, 24, Key::Right), Act::Nothing);
        // вверх и вниз — на ближайшую по горизонтали в соседнем ряду
        assert_eq!(key(&stops, 21, Key::Down), Act::Focus(24));
        assert_eq!(key(&stops, 22, Key::Down), Act::Focus(24), "под третьей никого — ближайшая вторая");
        assert_eq!(key(&stops, 23, Key::Up), Act::Focus(20));
        assert_eq!(key(&stops, 20, Key::Up), Act::Nothing, "из группы стрелки не выходят");
        assert_eq!(key(&stops, 23, Key::Down), Act::Nothing);
        assert_eq!(key(&stops, 23, Key::Home), Act::Focus(20));
        assert_eq!(key(&stops, 21, Key::End), Act::Focus(24));
        assert_eq!(key(&stops, 23, Key::Press), Act::Press(23));
    }

    #[test]
    fn every_element_is_reachable_with_tab_and_arrows() {
        let stops = page();
        // от каждой остановки Tab расходимся стрелками, Home и End во все стороны, пока есть новое
        let mut seen: Vec<usize> = Vec::new();
        let mut todo = tab_trip(&stops, false);
        while let Some(focus) = todo.pop() {
            if seen.contains(&focus) {
                continue;
            }
            seen.push(focus);
            for k in [Key::Left, Key::Right, Key::Up, Key::Down, Key::Home, Key::End] {
                if let Act::Focus(id) = key(&stops, focus, k) {
                    todo.push(id);
                }
            }
        }
        let mut all: Vec<usize> = stops.iter().map(|s| s.id).collect();
        all.sort();
        seen.sort();
        assert_eq!(seen, all, "до каждого элемента можно дойти");
    }

    #[test]
    fn slider_moves_in_steps_of_five_and_stops_at_the_ends() {
        let stops = page();
        let at = |transp: u32, k: Key| on_key(&stops, SLIDER_PLATE, k, 3, transp);
        assert_eq!(at(45, Key::Right), Act::Slider(50));
        assert_eq!(at(45, Key::Left), Act::Slider(40));
        assert_eq!(at(45, Key::Up), Act::Slider(50), "вверх — то же, что вправо");
        assert_eq!(at(45, Key::Down), Act::Slider(40));
        assert_eq!(at(45, Key::Home), Act::Slider(0));
        assert_eq!(at(45, Key::End), Act::Slider(90));
        // края: дальше некуда — и перерисовывать нечего
        assert_eq!(at(0, Key::Left), Act::Nothing);
        assert_eq!(at(0, Key::Home), Act::Nothing);
        assert_eq!(at(90, Key::Right), Act::Nothing);
        assert_eq!(at(90, Key::End), Act::Nothing);
        assert_eq!(at(85, Key::Right), Act::Slider(90));
        assert_eq!(at(5, Key::Left), Act::Slider(0));
        // значение не на шаге (из config.ini): первая стрелка ставит на ближайший шаг в свою сторону
        assert_eq!(at(63, Key::Right), Act::Slider(65));
        assert_eq!(at(63, Key::Left), Act::Slider(60));
        assert_eq!(at(3, Key::Left), Act::Slider(0));
        assert_eq!(at(88, Key::Right), Act::Slider(90));
        // весь путь стрелкой вправо: 18 шагов по 5
        let (mut v, mut steps) = (0, 0);
        while let Act::Slider(n) = at(v, Key::Right) {
            assert_eq!(n, v + 5);
            v = n;
            steps += 1;
        }
        assert_eq!((v, steps), (90, 18));
        // Enter и пробел ползунок не трогают; Tab уходит с него, как с любого элемента
        assert_eq!(at(45, Key::Press), Act::Nothing);
        assert_eq!(at(45, Key::Tab), Act::Focus(NAV + 2));
    }

    #[test]
    fn enter_presses_the_focused_element_and_nothing_else() {
        let stops = page();
        for id in [10, 22, 30, 31, 248, NAV + 5] {
            assert_eq!(key(&stops, id, Key::Press), Act::Press(id));
        }
        assert_eq!(key(&stops, 0, Key::Press), Act::Nothing, "фокуса нет — нажимать нечего");
        assert_eq!(key(&stops, 999, Key::Press), Act::Nothing);
    }

    #[test]
    fn keys_that_do_not_depend_on_the_focus() {
        let stops = page();
        for focus in [0, 10, 22, 244, SLIDER_PLATE, NAV + 2] {
            assert_eq!(key(&stops, focus, Key::Escape), Act::Close);
            assert_eq!(key(&stops, focus, Key::PageUp), Act::Scroll(Scroll::Screen(-1)));
            assert_eq!(key(&stops, focus, Key::PageDown), Act::Scroll(Scroll::Screen(1)));
            assert_eq!(key(&stops, focus, Key::NextPage), Act::Page(3));
            assert_eq!(key(&stops, focus, Key::PrevPage), Act::Page(1));
        }
        // разделы листаются по кругу
        assert_eq!(on_key(&stops, 0, Key::NextPage, PAGES.len() - 1, 0), Act::Page(0));
        assert_eq!(on_key(&stops, 0, Key::PrevPage, 0, 0), Act::Page(PAGES.len() - 1));
    }

    #[test]
    fn arrows_scroll_when_no_control_takes_them() {
        let stops = page();
        // фокуса нет или он на кнопке/переключателе — стрелки прокручивают содержимое
        for focus in [0, 10, 30] {
            assert_eq!(key(&stops, focus, Key::Up), Act::Scroll(Scroll::Line(-1)));
            assert_eq!(key(&stops, focus, Key::Down), Act::Scroll(Scroll::Line(1)));
            assert_eq!(key(&stops, focus, Key::Home), Act::Scroll(Scroll::Top));
            assert_eq!(key(&stops, focus, Key::End), Act::Scroll(Scroll::Bottom));
            assert_eq!(key(&stops, focus, Key::Left), Act::Nothing);
            assert_eq!(key(&stops, focus, Key::Right), Act::Nothing);
        }
    }

    #[test]
    fn city_field_and_found_cities() {
        let field = one(CITY_EDIT, 270, 200, 320, 40);
        let find = one(CITY_SEARCH, 600, 201, 90, 38);
        let mut stops = vec![one(10, 252, 100, 676, 62), field, find, one(40, 800, 330, 100, 38)];
        // Tab входит в поле и выходит из него
        assert_eq!(key(&stops, 10, Key::Tab), Act::Focus(CITY_EDIT));
        assert_eq!(key(&stops, CITY_EDIT, Key::Tab), Act::Focus(CITY_SEARCH));
        assert_eq!(key(&stops, CITY_EDIT, Key::BackTab), Act::Focus(10));
        assert_eq!(key(&stops, CITY_SEARCH, Key::BackTab), Act::Focus(CITY_EDIT));
        // пока ничего не найдено, стрелка вниз остаётся полю; остальные стрелки — курсор в тексте
        for k in [Key::Down, Key::Up, Key::Left, Key::Right, Key::Home, Key::End] {
            assert_eq!(key(&stops, CITY_EDIT, k), Act::Nothing, "{k:?}");
        }
        // нашлись города (два ряда): вниз из поля — на первый, дальше стрелки, Enter выбирает
        stops.extend([
            opt(5, CITY_PICK, 270, 280, false),
            opt(5, CITY_PICK + 1, 340, 280, false),
            opt(5, CITY_PICK + 2, 270, 320, false),
        ]);
        assert_eq!(key(&stops, CITY_EDIT, Key::Down), Act::Focus(CITY_PICK));
        assert_eq!(key(&stops, CITY_SEARCH, Key::Tab), Act::Focus(CITY_PICK));
        assert_eq!(key(&stops, CITY_PICK, Key::Right), Act::Focus(CITY_PICK + 1));
        assert_eq!(key(&stops, CITY_PICK, Key::Down), Act::Focus(CITY_PICK + 2));
        assert_eq!(key(&stops, CITY_PICK + 1, Key::Press), Act::Press(CITY_PICK + 1));
        // из верхнего ряда вверх — обратно в поле; из нижнего — на ряд выше
        assert_eq!(key(&stops, CITY_PICK + 1, Key::Up), Act::Focus(CITY_EDIT));
        assert_eq!(key(&stops, CITY_PICK + 2, Key::Up), Act::Focus(CITY_PICK));
        assert_eq!(key(&stops, CITY_PICK + 2, Key::Tab), Act::Focus(40));
    }

    #[test]
    fn focus_survives_a_rebuilt_list() {
        let before = page();
        // настройку поменяли: выше появился новый переключатель, всё сдвинулось, порядок рисования другой
        let mut after: Vec<Stop> = before
            .iter()
            .rev()
            .map(|s| Stop {
                r: RECT {
                    top: s.r.top + if s.pinned { 0 } else { 74 },
                    bottom: s.r.bottom + if s.pinned { 0 } else { 74 },
                    ..s.r
                },
                ..*s
            })
            .collect();
        after.insert(3, one(11, 252, 100, 676, 62));
        for id in [10, 22, 31, 247, SLIDER_PLATE, NAV + 6] {
            assert_eq!(resolve(&after, id, None, NAV + 2), id, "элемент {id} на месте — фокус на нём же");
        }
        // и ходит фокус по новому списку от того же элемента
        assert_eq!(key(&after, 10, Key::BackTab), Act::Focus(11));
        assert_eq!(key(&after, 31, Key::Tab), Act::Focus(244));
        assert_eq!(resolve(&after, 0, None, NAV + 2), 0, "фокуса не было — он и не появляется");
    }

    #[test]
    fn vanished_element_hands_the_focus_to_the_nearest_one() {
        let stops = page();
        // пропала кнопка под кнопками 30 и 31 (как «Вернуть последние скрытые»): ближе всех — 30 над ней
        let gone = RECT {
            left: 270,
            top: 346,
            right: 470,
            bottom: 384,
        };
        // сама сетка стоит на том же месте — убираем её, чтобы осталась только кнопка сверху
        let without_grid: Vec<Stop> = stops.iter().copied().filter(|s| s.group != 3).collect();
        assert_eq!(resolve(&without_grid, 99, Some((gone, false)), NAV + 2), 30);
        // пропал ряд найденных городов: фокус переходит к тому, что рядом, а не в боковое меню
        let far_down = RECT {
            left: 600,
            top: 900,
            right: 700,
            bottom: 932,
        };
        assert_eq!(resolve(&stops, 99, Some((far_down, false)), NAV + 2), SLIDER_PLATE);
        // пропала строка меню — ближайшая строка меню, а не содержимое рядом
        let nav_row = RECT {
            left: 12,
            top: 84 + 8 * 46,
            right: 208,
            bottom: 84 + 8 * 46 + 42,
        };
        assert_eq!(resolve(&stops, 99, Some((nav_row, true)), NAV + 2), NAV + 7);
        // где был элемент, неизвестно (сменили раздел): строка открытого раздела в меню
        assert_eq!(resolve(&stops, 99, None, NAV + 2), NAV + 2);
        // нет и её — первый по порядку обхода
        let content: Vec<Stop> = stops.iter().copied().filter(|s| !s.pinned).collect();
        assert_eq!(resolve(&content, 99, None, NAV + 2), 10);
        assert_eq!(resolve(&content, 99, Some((nav_row, true)), NAV + 2), 10, "в том же слое никого");
        // пустой кадр фокус не сбрасывает
        assert_eq!(resolve(&[], 99, None, NAV + 2), 99);
    }

    #[test]
    fn old_place_is_translated_into_the_new_frame() {
        let old = [one(10, 252, 300, 676, 62), nav(0)[3]];
        // содержимое прокрутили на 120 точек вверх: элемент теперь на 120 выше, меню — где было
        let (r, pinned) = was_at(&old, 10, 120).unwrap();
        assert_eq!((r.left, r.top, r.right, r.bottom, pinned), (252, 180, 928, 242, false));
        let (r, pinned) = was_at(&old, NAV + 3, 120).unwrap();
        assert_eq!((r.top, r.bottom, pinned), (84 + 3 * 46, 84 + 3 * 46 + 42, true));
        assert_eq!(was_at(&old, 10, -40).unwrap().0.top, 340, "прокрутили обратно — элемент ниже");
        assert!(was_at(&old, 99, 0).is_none());
        assert!(was_at(&[], 10, 0).is_none());
    }

    #[test]
    fn reveal_scrolls_just_enough_to_show_the_element() {
        // окно 600, содержимого 2000 (предел прокрутки 1400), поле 16; кадр нарисован со сдвигом 300
        let go = |top: f32, bottom: f32, target: f32| reveal(top, bottom, 300.0, target, 600.0, 1400.0, 16.0);
        assert_eq!(go(100.0, 150.0, 300.0), 300.0, "виден целиком — прокрутка на месте");
        assert_eq!(go(16.0, 60.0, 300.0), 300.0, "ровно у поля — тоже");
        // ниже края: низ элемента встаёт на 16 точек выше низа окна
        assert_eq!(go(700.0, 750.0, 300.0), 300.0 + 750.0 - 584.0);
        assert_eq!(go(560.0, 610.0, 300.0), 326.0, "выглядывает наполовину — докручиваем");
        // выше края: верх элемента — на 16 точек ниже верха окна
        assert_eq!(go(-200.0, -150.0, 300.0), 300.0 - 200.0 - 16.0);
        assert_eq!(go(5.0, 40.0, 300.0), 289.0);
        // у самого начала и конца содержимого прокрутка упирается в пределы
        assert_eq!(go(-298.0, -250.0, 300.0), 0.0);
        assert_eq!(go(1650.0, 1690.0, 300.0), 1400.0);
        // элемент выше окна: показываем его начало
        assert_eq!(go(100.0, 900.0, 300.0), 300.0 + 100.0 - 16.0);
        // прокрутка уже едет к другой цели: считаем от цели, а не от того, что нарисовано
        assert_eq!(go(700.0, 750.0, 500.0), 500.0, "при цели 500 элемент и так будет виден");
        assert_eq!(go(100.0, 150.0, 800.0), 384.0, "а при цели 800 уедет вверх за край — возвращаем");
        // всё содержимое помещается в окно — прокручивать некуда
        assert_eq!(reveal(700.0, 750.0, 0.0, 0.0, 600.0, 0.0, 16.0), 0.0);
        assert_eq!(
            reveal(700.0, 750.0, 0.0, 0.0, 600.0, -50.0, 16.0),
            0.0,
            "предел не бывает отрицательным"
        );
    }

    #[test]
    fn keyboard_scroll_steps_and_limits() {
        let go = |target: f32, how: Scroll| scrolled(target, how, 600.0, 1400.0, 1.0);
        assert_eq!(go(300.0, Scroll::Line(1)), 360.0);
        assert_eq!(go(300.0, Scroll::Line(-1)), 240.0);
        assert_eq!(go(300.0, Scroll::Screen(1)), 820.0, "на высоту окна без 80 точек");
        assert_eq!(go(300.0, Scroll::Screen(-1)), 0.0);
        assert_eq!(go(300.0, Scroll::Top), 0.0);
        assert_eq!(go(300.0, Scroll::Bottom), 1400.0);
        assert_eq!(go(1390.0, Scroll::Line(1)), 1400.0, "за предел не уезжает");
        assert_eq!(go(10.0, Scroll::Line(-1)), 0.0);
        // крупный масштаб — шаги крупнее
        assert_eq!(scrolled(0.0, Scroll::Line(1), 600.0, 1400.0, 2.0), 120.0);
        // совсем низкое окно: страница — не меньше половины его высоты
        assert_eq!(scrolled(0.0, Scroll::Screen(1), 100.0, 1400.0, 1.0), 50.0);
        // прокручивать нечего
        assert_eq!(scrolled(0.0, Scroll::Bottom, 600.0, 0.0, 1.0), 0.0);
        assert_eq!(scrolled(0.0, Scroll::Line(1), 600.0, -20.0, 1.0), 0.0);
    }
}
