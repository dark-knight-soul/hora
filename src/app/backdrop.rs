// Фон под часами: копия обоев, масштабированная под экран. По ней часы подбирают цвет текста и
// рисуют «матовое стекло». Собирается в фоновом потоке после каждой смены обоев или экранов.
// Здесь же — слежение за мониторами, которые в момент смены обоев были закрыты окнами.
use super::{spawn_worker, App};
use crate::msg::{kill_timer, post, set_timer, T_BG, T_TRIM, T_UNCOVER, WM_BG_DONE};
use crate::msg::{tell_ui, UiNews};
use crate::util::log;
use crate::wallpaper::tick_ms;
use crate::{bg, clock, live, wallpaper};
use windows_sys::Win32::Foundation::{HWND, RECT};

/// Сборка фона — секунды. Не ответила за это время — считаем зависшей и разрешаем новую.
const BG_STALE_MS: u64 = 2 * 60 * 1000;

/// Сборка фона под часами: идёт ли она и что сделать после.
#[derive(Default)]
pub(super) struct BgState {
    /// Сборка идёт.
    busy: bool,
    /// Когда она начата (мс, wallpaper::tick_ms) — для срока давности.
    since: u64,
    /// Пока шла сборка, обои или экраны снова поменялись — собрать ещё раз.
    again: bool,
    /// Следующий готовый фон — показать, даже если он не изменился.
    force: bool,
    /// Мониторы, закрытые окнами в момент смены обоев (бит на монитор).
    covered: usize,
}

/// Какие мониторы сейчас закрыты окнами (развёрнутыми или во весь экран) — бит на монитор.
fn covered_mask() -> usize {
    let mons: Vec<(isize, (i32, i32, i32, i32))> = clock::monitors()
        .iter()
        .map(|m| (0, (m.rect.left, m.rect.top, m.rect.right, m.rect.bottom)))
        .collect();
    live::covered_monitors(&mons)
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is_some())
        .fold(0, |m, (i, _)| m | (1 << i.min(31)))
}

/// Какие мониторы открылись: были закрыты окнами в момент смены обоев (`before`), а сейчас (`now`) уже нет.
/// Бит на монитор.
fn uncovered(before: usize, now: usize) -> usize {
    before & !now
}

impl App {
    /// Собрать фон чуть позже (таймер T_BG): события об обоях и экранах приходят пачками.
    pub(crate) fn request_bg(&mut self) {
        set_timer(self.hwnd, T_BG, 700);
    }

    pub(crate) fn start_bg(&mut self) {
        let now = tick_ms();
        if self.bg.busy {
            let age = now.saturating_sub(self.bg.since);
            if age <= BG_STALE_MS {
                self.bg.again = true;
                return;
            }
            // Сборка фона спрашивает у Explorer, какие обои где стоят, и может зависнуть вместе с ним.
            // Без срока давности фон под часами после этого не обновлялся бы до перезапуска программы.
            log(&format!(
                "сборка фона под часами не ответила за {} с — считаю её зависшей и запускаю новую",
                age / 1000
            ));
        }
        self.bg.busy = true;
        self.bg.since = now;
        let cache = self.files.cache.clone();
        let rects: Vec<RECT> = clock::monitors().iter().map(|m| m.rect).collect();
        let hwnd = self.hwnd as usize;
        // «перерисовать в любом случае» относится именно к этой сборке (не к той, что шла раньше)
        let force = std::mem::take(&mut self.bg.force);
        let spawned = spawn_worker(move || {
            let changed = bg::build(&cache, &rects).unwrap_or(0);
            post(hwnd as HWND, WM_BG_DONE, changed, force as isize);
        });
        if !spawned {
            self.bg.busy = false;
            self.bg.force = force;
            log("не удалось запустить поток сборки фона под часами");
        }
    }

    pub(crate) fn bg_done(&mut self, mask: usize, force: bool) {
        self.bg.busy = false;
        if force {
            self.clock.bg_updated(usize::MAX, None); // без анимации — просто свежая картинка
        }
        if mask != 0 {
            // поверх видео накладка со старой картинкой только мелькнула бы — без анимации
            let anim = if self.shows_video() {
                None
            } else {
                clock::Anim::from_cfg(self.cfg.anim).map(|k| (k, self.cfg.anim_ms))
            };
            self.clock.bg_updated(mask, anim);
            tell_ui(UiNews::BgChanged);
        }
        self.tick_clock();
        if self.bg.again {
            self.bg.again = false;
            self.request_bg();
        }
        set_timer(self.hwnd, T_TRIM, 2000);
    }

    /// Обои только что сменились: запомнить, какие мониторы в этот момент закрыты окнами. На таких
    /// Windows новую картинку может не дорисовать — когда они откроются, обои и фон обновим ещё раз.
    pub(super) fn watch_covered(&mut self) {
        self.bg.covered = covered_mask();
        if self.bg.covered != 0 {
            set_timer(self.hwnd, T_UNCOVER, 2000);
        }
    }

    /// T_UNCOVER: монитор, закрытый окнами во время смены обоев, снова виден — обновляем обои и фон.
    pub(crate) fn uncover(&mut self) {
        set_timer(self.hwnd, T_UNCOVER, 2000); // шаг 2 с (повтор при занятом состоянии ставит 200 мс)
        if self.cfg.wall_mode == crate::config::WallMode::Span || self.shows_video() {
            self.bg.covered = 0;
        } else if !self.walls.is_picking() {
            // во время подбора ничего не делаем: change_done сам пересчитает, что закрыто
            let now = covered_mask();
            if uncovered(self.bg.covered, now) != 0 {
                self.bg.covered &= now;
                log("рабочий стол снова виден после смены обоев — обновляю обои и фон под часами");
                if !spawn_worker(wallpaper::reapply) {
                    log("не удалось запустить поток, чтобы поставить обои заново");
                }
                self.bg.force = true;
                set_timer(self.hwnd, T_BG, 1500);
            }
        }
        if self.bg.covered == 0 {
            kill_timer(self.hwnd, T_UNCOVER);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::uncovered;

    #[test]
    fn uncovered_monitors() {
        // были закрыты мониторы 0 и 1; сейчас закрыт только 1 — открылся 0
        assert_eq!(uncovered(0b011, 0b010), 0b001);
        // ничего не открылось (закрыт ещё и третий — он нас не интересует)
        assert_eq!(uncovered(0b011, 0b111), 0);
        assert_eq!(uncovered(0b011, 0b011), 0);
        // открылись все
        assert_eq!(uncovered(0b011, 0), 0b011);
        assert_eq!(uncovered(0, 0b111), 0);
    }
}
