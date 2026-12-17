// Обои: смена по таймеру и вручную, расписание тем, какие обои на каком мониторе.
// (Фон под часами — копия обоев под экран — в backdrop.rs.)
use super::job::{Ask, Finish, Scope, WallJob};
use super::{favorites_dir, local_hour, spawn_worker, App};
use crate::config::{self, Config, LiveMode, Source, WallMode};
use crate::i18n::tr;
use crate::msg::{kill_timer, post_parcel, set_timer};
use crate::msg::{tell_ui, UiNews};
use crate::msg::{T_AFTER_WP, T_RECHANGE, T_TRIM, T_WALL, T_WALL_WATCH, WM_MON_WALLS, WM_WP_DONE};
use crate::util::log;
use crate::wallpaper::{tick_ms, BusySince, MonitorWall, CHANGE_STALE_MS};
use crate::{clock, i18n, util, wallpaper};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

/// Снимок Windows «какие обои на каком мониторе».
pub(crate) type MonWalls = Vec<MonitorWall>;

/// Обои одного монитора, как их знает программа.
pub(crate) struct MonWall {
    /// Прямоугольник монитора на рабочем столе.
    pub(crate) rect: RECT,
    /// Файл обоев (None — Windows его не назвала или монитора нет в её снимке).
    pub(crate) file: Option<PathBuf>,
    /// Идентификатор монитора для Windows (пусто — монитора нет в её снимке).
    pub(crate) id: Vec<u16>,
}

/// Смена обоев: что стоит сейчас, когда меняли и идёт ли подбор.
pub(super) struct Walls {
    /// Учёт подбора: идёт ли он, для каких мониторов и что просили, пока он шёл.
    job: WallJob,
    /// Пока шёл подбор, поменяли категории — подобрать ещё раз по новым.
    change_again: bool,
    /// Обои, стоящие сейчас (одни или по одним на монитор). Их читает и поправляет ещё избранное
    /// (картинка переезжает между избранным и кэшем), а записывает в state.txt корень состояния.
    pub(super) current: Vec<PathBuf>,
    /// Когда меняли обои в последний раз (секунды Unix) — от этого момента считается период автосмены.
    pub(super) last_change: u64,
    /// Час, для которого последний раз проверяли расписание тем.
    slot_hour: u32,
    /// Обои каждого монитора (порядок clock::monitors).
    mon_walls: Vec<MonWall>,
    /// Сколько проверок часов после смены обоев уже сделано.
    after_checks: u32,
}

impl Walls {
    /// `hour` — текущий час: с него начинается слежение за расписанием тем.
    pub(super) fn new(hour: u32) -> Walls {
        Walls {
            job: WallJob::new(),
            change_again: false,
            current: Vec::new(),
            last_change: 0,
            slot_hour: hour,
            mon_walls: Vec::new(),
            after_checks: 0,
        }
    }

    /// Обои сейчас подбираются?
    pub(super) fn is_picking(&self) -> bool {
        self.job.is_busy()
    }
}

/// Не чаще раза в столько миллисекунд спрашиваем Windows, какие обои на каком мониторе
/// (per_monitor зовётся при каждой перерисовке окна настроек).
const MON_WALLS_GAP_MS: u64 = 5_000;
/// Запрос к Windows «какие обои где» обычно занимает доли секунды. Не ответил за это время —
/// считаем его зависшим вместе с Explorer и разрешаем новый.
const MON_WALLS_STALE_MS: u64 = 2 * 60 * 1000;
/// Сторож подбора обоев срабатывает чуть позже срока давности.
const WALL_WATCH_MS: u32 = (CHANGE_STALE_MS + 2_000) as u32;
// Проверка при сборке: сторож должен сработать позже срока давности (иначе он ничего не найдёт),
// а срок давности запроса обоев по мониторам — быть длиннее паузы между запросами.
const _: () = assert!(WALL_WATCH_MS as u64 > CHANGE_STALE_MS && MON_WALLS_STALE_MS > MON_WALLS_GAP_MS);

/// Можно ли сейчас спросить Windows про обои на мониторах: не чаще раза в MON_WALLS_GAP_MS и не больше
/// одного запроса сразу. Запрос, не ответивший за MON_WALLS_STALE_MS, считается зависшим — иначе один
/// зависший вызов к Explorer выключал бы эти запросы до перезапуска программы.
/// Возвращает «пропуск» (с ним запрос снимет свою отметку) и сколько провисел прежний запрос.
fn claim_mon_walls(flight: &BusySince, last: &AtomicU64, now: u64) -> Option<wallpaper::Claimed> {
    if now.saturating_sub(last.load(SeqCst)) < MON_WALLS_GAP_MS {
        return None;
    }
    let claimed = flight.claim(now, MON_WALLS_STALE_MS)?;
    last.store(now, SeqCst);
    Some(claimed)
}

/// Обои каждого монитора по снимку Windows — в порядке `mons` (сопоставление по прямоугольнику).
/// Монитор, которого в снимке нет, остаётся без файла и без идентификатора.
fn match_walls(mons: &[RECT], win: &[MonitorWall]) -> Vec<MonWall> {
    mons.iter()
        .map(|rect| {
            let hit = win.iter().find(|w| util::same_rect(&w.rect, rect));
            MonWall {
                rect: *rect,
                file: hit.and_then(|h| h.file.clone()),
                id: hit.map(|h| h.id.clone()).unwrap_or_default(),
            }
        })
        .collect()
}

/// Экраны сейчас те же, что были в снимке (столько же и на тех же местах)?
fn same_layout(now: &[RECT], snapshot: &[MonWall]) -> bool {
    now.len() == snapshot.len() && now.iter().zip(snapshot).all(|(a, b)| util::same_rect(a, &b.rect))
}

/// Номер монитора, в прямоугольник которого попадает точка (правый и нижний край — уже соседний монитор).
fn monitor_at(walls: &[MonWall], x: i32, y: i32) -> Option<usize> {
    walls.iter().position(|m| {
        let r = &m.rect;
        x >= r.left && x < r.right && y >= r.top && y < r.bottom
    })
}

/// Путь картинки в том виде, как его знает программа: если среди `known` есть файл с тем же именем
/// (картинка переехала из избранного в кэш, а Windows помнит старое место) — берём его.
fn known_path(known: &[PathBuf], p: PathBuf) -> PathBuf {
    let key = wallpaper::key_of(&p);
    known.iter().find(|c| wallpaper::key_of(c) == key).cloned().unwrap_or(p)
}

/// Началось другое время суток, и у него другие категории? Тогда возвращает номер нового времени суток.
/// `was` и `now` — часы (0..23): когда проверяли в прошлый раз и сейчас.
fn slot_changed(cfg: &Config, was: u32, now: u32) -> Option<usize> {
    let slot = cfg.slot_at(now);
    if !cfg.schedule || cfg.paused || slot == cfg.slot_at(was) || cfg.topics_at(now) == cfg.topics_at(was) {
        return None;
    }
    Some(slot)
}

/// Через сколько миллисекунд менять обои: interval_min — период из настроек (минуты), elapsed — сколько
/// секунд прошло с прошлой смены. Период уже прошёл — через 2 с. Таймер Windows не длиннее суток:
/// для длинных периодов ждём сутки и считаем заново.
fn wall_wait_ms(interval_min: u32, elapsed: u64) -> u32 {
    let period = interval_min as u64 * 60;
    let wait = if elapsed >= period { 2 } else { period - elapsed };
    (wait.min(24 * 3600) * 1000) as u32
}

/// Через сколько миллисекунд повторить неудавшуюся смену обоев: через 5 минут или раньше, если период
/// короче (но не чаще раза в минуту). None — автосмены нет (пауза или «только вручную»), повторять нечего.
fn retry_wait_ms(interval_min: u32, paused: bool) -> Option<u32> {
    if paused || interval_min == 0 {
        return None;
    }
    Some((interval_min.min(5) * 60 * 1000).max(60_000))
}

/// Имена поставленных картинок через запятую — для строки состояния и подсказки у значка.
fn names_of(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Что стоит на всех мониторах после смены обоев только на одном: по данным Windows (`walls`), но путь
/// берём тот, что знает программа (`known`). Windows ничего не сказала — хотя бы только что поставленные.
fn current_after_partial(walls: &[MonWall], known: &[PathBuf], set_now: &[PathBuf]) -> Vec<PathBuf> {
    let all: Vec<PathBuf> = walls.iter().filter_map(|m| m.file.clone()).map(|p| known_path(known, p)).collect();
    if all.is_empty() {
        set_now.to_vec()
    } else {
        all
    }
}

/// Что делать, когда сработал таймер смены обоев.
#[derive(Debug, PartialEq)]
enum WallDue {
    /// Период прошёл — менять обои.
    Change,
    /// Период прошёл, но видео выбрано вручную и меняться само не должно — начать отсчёт заново.
    Restart,
    /// Период ещё не прошёл (таймер Windows не длиннее суток) — ждать дальше.
    Wait,
}

/// `interval_min` — период из настроек (минуты), `elapsed` — секунд с прошлой смены,
/// `fixed_video` — стоит видео, выбранное вручную. Пять секунд запаса — на неточность таймера.
fn wall_due_action(interval_min: u32, elapsed: u64, fixed_video: bool) -> WallDue {
    if elapsed + 5 < interval_min as u64 * 60 {
        WallDue::Wait
    } else if fixed_video {
        WallDue::Restart
    } else {
        WallDue::Change
    }
}

/// Проверка часов после смены обоев: всего их две. По числу уже сделанных возвращает новое значение
/// счётчика и нужна ли ещё одна проверка (после последней счётчик обнуляется — для следующей смены).
fn after_wp_step(done: u32) -> (u32, bool) {
    if done + 1 < 2 {
        (done + 1, true)
    } else {
        (0, false)
    }
}

impl App {
    /// Обои, стоящие сейчас (одни или по одним на монитор).
    pub(crate) fn current(&self) -> &[PathBuf] {
        &self.walls.current
    }

    /// Когда меняли обои в последний раз (секунды Unix).
    pub(crate) fn last_change(&self) -> u64 {
        self.walls.last_change
    }

    /// Обои каждого монитора (порядок clock::monitors).
    pub(crate) fn mon_walls(&self) -> &[MonWall] {
        &self.walls.mon_walls
    }

    /// Период автосмены поменяли — отсчёт нового начинается с этого момента.
    pub(crate) fn restart_interval(&mut self) {
        self.walls.last_change = util::now_unix();
        self.save_state();
    }

    /// Узнать у Windows, какие обои на каком мониторе, — в фоновом потоке (COM к Explorer может
    /// зависнуть вместе с ним); ответ придёт сообщением WM_MON_WALLS.
    pub(crate) fn refresh_mon_walls(&self) {
        static FLIGHT: BusySince = BusySince::new();
        static LAST: AtomicU64 = AtomicU64::new(0);
        let Some(claimed) = claim_mon_walls(&FLIGHT, &LAST, tick_ms()) else {
            return;
        };
        if let Some(ms) = claimed.stuck_ms {
            log(&format!(
                "запрос к Windows «какие обои на каком мониторе» не ответил за {} с — считаю его зависшим, спрашиваю заново",
                ms / 1000
            ));
        }
        let hwnd = self.hwnd as usize;
        let token = claimed.token;
        let spawned = spawn_worker(move || {
            let walls: MonWalls = wallpaper::on_monitors();
            post_parcel(hwnd, WM_MON_WALLS, 0, walls);
            FLIGHT.release(token);
        });
        if !spawned {
            FLIGHT.release(token);
            log("не удалось запустить поток для запроса обоев по мониторам");
        }
    }

    /// Обои каждого монитора по снимку Windows — в порядке clock::monitors (сопоставление по прямоугольнику).
    pub(crate) fn set_mon_walls(&mut self, win: MonWalls) {
        let mons: Vec<RECT> = clock::monitors().iter().map(|m| m.rect).collect();
        self.walls.mon_walls = match_walls(&mons, &win);
    }

    /// Разные обои на нескольких мониторах — тогда «в избранное» и «не нравится» спрашивают, какой экран.
    /// Если экраны с тех пор поменялись (отключили монитор, вошли по RDP) — снимок устарел: считаем,
    /// что выбора нет (действие — на все экраны), и просим свежий снимок.
    pub(crate) fn per_monitor(&self) -> bool {
        if self.cfg.wall_mode != WallMode::PerMonitor || self.walls.mon_walls.iter().filter(|m| m.file.is_some()).count() < 2 {
            return false;
        }
        let now: Vec<RECT> = clock::monitors().iter().map(|m| m.rect).collect();
        let same = same_layout(&now, &self.walls.mon_walls);
        if !same {
            self.refresh_mon_walls();
        }
        same
    }

    /// Номер монитора под курсором мыши (только когда обои на мониторах разные).
    pub(crate) fn monitor_under_cursor(&self) -> Option<usize> {
        if !self.per_monitor() {
            return None;
        }
        let mut pt = POINT { x: 0, y: 0 };
        // SAFETY: GetCursorPos только записывает координаты в переданную структуру; она жива весь вызов.
        unsafe { GetCursorPos(&mut pt) };
        monitor_at(&self.walls.mon_walls, pt.x, pt.y)
    }

    /// Обои монитора i — в том виде, как их знает программа (путь мог смениться: избранное ↔ кэш).
    pub(crate) fn targets_on(&self, i: usize) -> Vec<PathBuf> {
        match self.walls.mon_walls.get(i).and_then(|m| m.file.clone()) {
            Some(p) => vec![known_path(&self.walls.current, p)],
            None => Vec::new(),
        }
    }

    /// Раз в минуту (по тику часов): если началось другое время суток и у него другие категории —
    /// сразу ставим подходящие обои.
    pub(crate) fn check_schedule(&mut self) {
        let hour = local_hour();
        if hour == self.walls.slot_hour {
            return;
        }
        // обои сейчас подбираются (или ставится видео) — проверим на следующем тике, смену не теряем
        if self.walls.is_picking() {
            return;
        }
        let slot = slot_changed(&self.cfg, self.walls.slot_hour, hour);
        self.walls.slot_hour = hour;
        let Some(slot) = slot else { return };
        // темы — это картинки с Wallhaven; видео и «своя папка»/«избранное» расписание не трогает
        if self.shows_video() || matches!(self.cfg.source, Source::Folder | Source::Favorites) {
            return;
        }
        log(&format!("расписание тем: {} — ставлю подходящие обои", config::SLOTS[slot]));
        self.start_change();
    }

    // ---- обои ----
    /// Назначить следующую смену обоев по таймеру (на паузе и при «только вручную» таймера нет).
    pub(crate) fn schedule_wallpaper(&mut self) {
        kill_timer(self.hwnd, T_WALL);
        if self.cfg.paused || self.cfg.interval_min == 0 {
            return;
        }
        let elapsed = util::now_unix().saturating_sub(self.walls.last_change);
        set_timer(self.hwnd, T_WALL, wall_wait_ms(self.cfg.interval_min, elapsed));
    }

    /// T_WALL: пришло время менять обои.
    pub(crate) fn wall_due(&mut self) {
        kill_timer(self.hwnd, T_WALL);
        let elapsed = util::now_unix().saturating_sub(self.walls.last_change);
        let fixed_video = self.cfg.live == LiveMode::Video && !self.cfg.video_rotate;
        match wall_due_action(self.cfg.interval_min, elapsed, fixed_video) {
            WallDue::Change => self.start_change(),
            WallDue::Restart => {
                self.walls.last_change = util::now_unix();
                self.schedule_wallpaper();
            }
            WallDue::Wait => self.schedule_wallpaper(),
        }
    }

    /// T_RECHANGE: категории перестали щёлкать — подбираем обои по новым настройкам.
    pub(crate) fn rechange(&mut self) {
        kill_timer(self.hwnd, T_RECHANGE);
        if self.cfg.live == LiveMode::Video {
            // за эти 1,2 с включили видео — картинки не меняем, видео не трогаем
        } else if self.walls.is_picking() {
            self.walls.change_again = true; // идёт подбор по старым настройкам — повторим после него
        } else {
            self.start_change();
        }
    }

    /// T_AFTER_WP: проверить часы после смены обоев (Explorer мог пересоздать слой обоев и закрыть их).
    pub(crate) fn after_wallpaper(&mut self) {
        // первая проверка через 1,5 с, вторая — ещё через 2,5 с (Explorer может доделывать переход)
        kill_timer(self.hwnd, T_AFTER_WP);
        self.tick_clock();
        let (checks, again) = after_wp_step(self.walls.after_checks);
        self.walls.after_checks = checks;
        if again {
            set_timer(self.hwnd, T_AFTER_WP, 2500);
        }
    }

    pub(crate) fn start_change(&mut self) {
        self.start_change_on(None);
    }

    /// Подобрать обои; only — только для этого монитора (остальные остаются).
    pub(crate) fn start_change_on(&mut self, only: Option<Vec<u16>>) {
        // в режиме видео картинки не меняем (их всё равно не видно) — меняем само видео
        if self.cfg.live == LiveMode::Video {
            self.next_video();
            return;
        }
        let scope = Scope::from_only(only);
        let ticket = match self.walls.job.ask(scope.clone(), tick_ms(), CHANGE_STALE_MS) {
            Ask::Start { ticket, stuck_ms } => {
                if let Some(ms) = stuck_ms {
                    log(&format!(
                        "прошлый подбор обоев не ответил за {} с — считаю его зависшим и запускаю новый",
                        ms / 1000
                    ));
                }
                ticket
            }
            Ask::Covered => {
                // Подбор уже идёт и сменит обои там, где просят. Второй подряд не запускаем (он дал бы
                // лишнюю смену сразу за первой), но и молча не отмахиваемся: это видно в меню и в журнале.
                self.say_picking("просьба сменить обои пришла во время подбора — он уже идёт, второй не нужен");
                return;
            }
            Ask::Queued => {
                self.say_picking("просьба сменить обои на другом мониторе пришла во время подбора — выполню сразу после него");
                return;
            }
        };
        self.set_tip(tr("Hora — подбираю обои…"));
        let mut cfg = self.cfg.clone();
        // расписание тем: вместо основных категорий — категории этого времени суток
        cfg.topics = self.cfg.topics_at(local_hour()).to_string();
        self.refresh_lists();
        let (cache, folder, banned) = (self.files.cache.clone(), self.folder(), self.lists.banned().to_vec());
        let dirs = wallpaper::Dirs {
            cache,
            folder,
            favorites: favorites_dir(),
            banned,
        };
        let current = self.walls.current.clone();
        let (mon, _) = clock::primary_monitor();
        let screen = (mon.right - mon.left, mon.bottom - mon.top);
        let hwnd = self.hwnd as usize;
        let only = scope.into_only();
        let spawned = spawn_worker(move || {
            let out: wallpaper::Outcome = wallpaper::change(&cfg, &dirs, &current, screen, only.as_deref());
            post_parcel(hwnd, WM_WP_DONE, ticket as usize, out);
        });
        if spawned {
            // сторож: если поток так и не ответит (завис на вызове к Explorer), подбор будет списан
            set_timer(self.hwnd, T_WALL_WATCH, WALL_WATCH_MS);
        } else {
            // Поток не создался. Раньше здесь только снимался флаг — и автосмена вставала: таймер смены
            // к этому моменту уже остановлен, а завести его заново было некому. Теперь это обычная
            // неудача смены: ошибка видна, повтор назначен.
            self.walls.job.abort(ticket);
            self.change_failed(Some(tr("не удалось запустить подбор обоев").into()));
        }
    }

    /// Обои уже подбираются: показать это в строке состояния (её видно в меню) и записать в журнал.
    fn say_picking(&mut self, note: &str) {
        log(note);
        self.status.say(tr("подбираю обои…").into());
        tell_ui(UiNews::Refresh);
    }

    /// T_WALL_WATCH: подбор обоев идёт слишком долго. Если срок давности вышел — списываем его как
    /// зависший, иначе смена обоев (и автосмена тоже) была бы выключена до перезапуска программы.
    pub(crate) fn wall_watch(&mut self) {
        kill_timer(self.hwnd, T_WALL_WATCH);
        match self.walls.job.expire(tick_ms(), CHANGE_STALE_MS) {
            Some(ms) => {
                self.walls.change_again = false;
                log(&format!("подбор обоев не ответил за {} с — считаю его зависшим", ms / 1000));
                self.change_failed(Some(tr("подбор обоев не ответил вовремя").into()));
            }
            // подбор ещё идёт, а срок не вышел (таймер сработал раньше времени) — проверим позже
            None if self.walls.is_picking() => set_timer(self.hwnd, T_WALL_WATCH, 30_000),
            None => {}
        }
    }

    /// Фоновый подбор обоев закончился (удачно или нет). `ticket` — номер подбора, с которым его запускали.
    pub(crate) fn change_done(&mut self, ticket: u32, mut out: wallpaper::Outcome) {
        let next = match self.walls.job.finish(ticket) {
            Finish::Ours { next } => next,
            Finish::Late => return self.late_change(out),
        };
        kill_timer(self.hwnd, T_WALL_WATCH);
        set_timer(self.hwnd, T_AFTER_WP, 1500);
        let changed = !out.paths.is_empty();
        if changed {
            self.change_applied(&mut out);
        } else {
            self.change_failed(out.error.take());
        }
        // фон под часами — под новые обои; часы могли «потеряться», если Explorer пересоздал слой обоев
        if !out.walls.is_empty() {
            self.set_mon_walls(std::mem::take(&mut out.walls));
        }
        if changed && self.cfg.wall_mode != WallMode::Span {
            self.watch_covered();
        }
        self.start_bg();
        self.tick_clock();
        set_timer(self.hwnd, T_TRIM, 3000);
        if std::mem::take(&mut self.walls.change_again) {
            // подбор шёл по старым категориям — сразу подбираем ещё раз, по новым
            log("категории поменялись во время подбора — подбираю ещё раз");
            self.start_change();
        } else if let Some(scope) = next.filter(|_| changed) {
            // Пока шёл подбор для одного монитора, просили другое. После неудачи не выполняем:
            // сеть, скорее всего, лежит — ошибка показана, а повтор назначен таймером.
            log("выполняю просьбу сменить обои, пришедшую во время подбора");
            self.start_change_on(scope.into_only());
        }
    }

    /// Ответил подбор, который уже списан как зависший. На учёт он не влияет (может идти новый подбор),
    /// но если обои он всё-таки поставил — запоминаем, что теперь стоит на столе.
    fn late_change(&mut self, mut out: wallpaper::Outcome) {
        if out.paths.is_empty() {
            log("списанный подбор обоев ответил с опозданием и ничего не поставил");
            return;
        }
        log("списанный подбор обоев ответил с опозданием и поставил обои — запоминаю их");
        self.change_applied(&mut out);
        self.start_bg();
        self.tick_clock();
        set_timer(self.hwnd, T_TRIM, 3000);
    }

    /// Новые обои поставлены: запомнить, что где стоит, и назначить следующую смену.
    fn change_applied(&mut self, out: &mut wallpaper::Outcome) {
        self.set_mon_walls(std::mem::take(&mut out.walls));
        if out.partial {
            // сменили только один монитор: обои всех экранов — по данным Windows, но путь берём
            // тот, что знает программа (файл мог переехать из избранного в кэш, а Windows помнит старый)
            let mut known = self.walls.current.clone();
            known.extend(out.paths.iter().cloned());
            self.walls.current = current_after_partial(&self.walls.mon_walls, &known, &out.paths);
        } else {
            self.walls.current = out.paths.clone();
        }
        self.walls.last_change = util::now_unix();
        let name = names_of(&out.paths);
        self.status.say(name.clone());
        self.set_tip(
            &(if i18n::en() {
                format!("Hora\nWallpaper: {name}")
            } else {
                format!("Hora\nОбои: {name}")
            }),
        );
        if let Some(e) = &out.error {
            log(&format!("обои поставлены из запасного источника: {e}"));
        }
        self.save_state();
        self.schedule_wallpaper();
    }

    /// Обои сменить не удалось: показать ошибку и назначить повтор.
    fn change_failed(&mut self, error: Option<String>) {
        let e = error.unwrap_or_else(|| tr("неизвестная ошибка").into());
        log(&format!("не удалось сменить обои: {e}"));
        // запись об ошибке — с признаком: окно настроек покажет её красным на любом языке
        self.status.fail(if i18n::en() {
            format!("error: {e}")
        } else {
            format!("ошибка: {e}")
        });
        let tip = if i18n::en() {
            format!("Could not change the wallpaper: {e}")
        } else {
            format!("Не удалось сменить обои: {e}")
        };
        self.set_tip(&format!("Hora\n{tip}"));
        // повторим через 5 минут (или раньше, если интервал короче)
        if let Some(retry) = retry_wait_ms(self.cfg.interval_min, self.cfg.paused) {
            set_timer(self.hwnd, T_WALL, retry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    fn wall(id: &str, rect: RECT, file: Option<&str>) -> MonitorWall {
        MonitorWall {
            id: util::wide(id),
            rect,
            file: file.map(PathBuf::from),
        }
    }

    fn entry(rect: RECT, file: Option<&str>) -> MonWall {
        MonWall {
            rect,
            file: file.map(PathBuf::from),
            id: util::wide("id"),
        }
    }

    // через сколько менять обои
    #[test]
    fn wallpaper_timer() {
        assert_eq!(wall_wait_ms(5, 0), 300_000); // только что сменили — ждём весь период
        assert_eq!(wall_wait_ms(5, 290), 10_000); // осталось 10 с
        assert_eq!(wall_wait_ms(5, 300), 2_000); // период прошёл — почти сразу
        assert_eq!(wall_wait_ms(5, 1_000_000), 2_000); // давно прошёл (компьютер был выключен)
        assert_eq!(wall_wait_ms(1440, 0), 86_400_000); // ровно сутки
                                                       // период длиннее суток: таймер ставим на сутки, остаток досчитаем, когда он сработает
        assert_eq!(wall_wait_ms(4320, 0), 86_400_000);
        assert_eq!(wall_wait_ms(4320, 4320 * 60 - 30), 30_000);
    }

    // Смена не удалась (или поток подбора не создался) — таймер смены заводится заново.
    // Раньше после несозданного потока таймера не было вовсе: обои не менялись до перезапуска.
    #[test]
    fn failed_change_is_retried() {
        // обычный период — повтор через 5 минут
        assert_eq!(retry_wait_ms(30, false), Some(300_000));
        assert_eq!(retry_wait_ms(1440, false), Some(300_000));
        // период короче 5 минут — повтор через период, но не чаще раза в минуту
        assert_eq!(retry_wait_ms(2, false), Some(120_000));
        assert_eq!(retry_wait_ms(1, false), Some(60_000));
        // пауза или «только вручную» — автосмены нет, повторять нечего
        assert_eq!(retry_wait_ms(30, true), None);
        assert_eq!(retry_wait_ms(0, false), None);
    }

    #[test]
    fn mon_walls_are_asked_once_at_a_time_and_not_too_often() {
        let (flight, last) = (BusySince::new(), AtomicU64::new(0));
        let t0 = 100_000;
        let first = claim_mon_walls(&flight, &last, t0).expect("первый запрос идёт");
        assert_eq!(first.stuck_ms, None);
        // запрос ещё не ответил — второй не запускаем, сколько бы ни прошло (в пределах срока давности)
        assert!(claim_mon_walls(&flight, &last, t0 + 1).is_none());
        assert!(claim_mon_walls(&flight, &last, t0 + MON_WALLS_GAP_MS + 1).is_none());
        // ответил — но чаще раза в 5 с всё равно не спрашиваем
        flight.release(first.token);
        assert!(claim_mon_walls(&flight, &last, t0 + MON_WALLS_GAP_MS - 1).is_none());
        let second = claim_mon_walls(&flight, &last, t0 + MON_WALLS_GAP_MS).expect("пауза прошла");
        assert_eq!(second.stuck_ms, None);
    }

    // Вызов к Explorer завис и не вернулся. Раньше отметку «запрос идёт» снимал только сам поток —
    // и запросы «какие обои где» прекращались до перезапуска программы.
    #[test]
    fn stuck_mon_walls_request_is_replaced_after_stale_time() {
        let (flight, last) = (BusySince::new(), AtomicU64::new(0));
        let t0 = 100_000;
        let stuck = claim_mon_walls(&flight, &last, t0).unwrap();
        assert!(claim_mon_walls(&flight, &last, t0 + MON_WALLS_STALE_MS).is_none());
        let late = t0 + MON_WALLS_STALE_MS + 1;
        let fresh = claim_mon_walls(&flight, &last, late).expect("зависший запрос заменяем новым");
        assert_eq!(fresh.stuck_ms, Some(MON_WALLS_STALE_MS + 1));
        // зависший поток всё-таки очнулся и «снимает отметку» — новую, чужую, он не трогает
        flight.release(stuck.token);
        assert!(flight.is_busy(late + 1, MON_WALLS_STALE_MS));
        flight.release(fresh.token);
        assert!(!flight.is_busy(late + 1, MON_WALLS_STALE_MS));
    }

    #[test]
    fn walls_are_matched_to_monitors_by_rectangle() {
        let (left, right) = (rect(0, 0, 1920, 1080), rect(1920, 0, 4480, 1440));
        // Windows перечисляет мониторы в своём порядке — не в нашем
        let win = [
            wall("R", right, Some("C:\\cache\\r.jpg")),
            wall("L", left, Some("C:\\cache\\l.jpg")),
        ];
        let got = match_walls(&[left, right], &win);
        assert_eq!(got[0].file, Some(PathBuf::from("C:\\cache\\l.jpg")));
        assert_eq!(got[0].id, util::wide("L"));
        assert_eq!(got[1].file, Some(PathBuf::from("C:\\cache\\r.jpg")));
        assert_eq!(got[1].id, util::wide("R"));
        assert!(util::same_rect(&got[1].rect, &right));
        // монитора в снимке нет (только что подключили) — без файла и без идентификатора
        let third = rect(-1280, 0, 0, 1024);
        let got = match_walls(&[left, third], &win);
        let lone = &got[1];
        assert!(lone.file.is_none() && lone.id.is_empty());
        // на мониторе сплошной цвет — файла нет, а идентификатор есть
        let got = match_walls(&[left], &[wall("L", left, None)]);
        let plain = &got[0];
        assert!(plain.file.is_none() && !plain.id.is_empty());
        assert!(match_walls(&[], &win).is_empty());
    }

    #[test]
    fn layout_change_is_noticed() {
        let (a, b) = (rect(0, 0, 1920, 1080), rect(1920, 0, 3840, 1080));
        let snapshot = [entry(a, Some("a.jpg")), entry(b, Some("b.jpg"))];
        assert!(same_layout(&[a, b], &snapshot));
        // монитор отключили
        assert!(!same_layout(&[a], &snapshot));
        // подключили третий
        assert!(!same_layout(&[a, b, rect(3840, 0, 5760, 1080)], &snapshot));
        // тот же набор, но второй теперь слева (или сменил разрешение)
        assert!(!same_layout(&[a, rect(-1920, 0, 0, 1080)], &snapshot));
        assert!(!same_layout(&[a, rect(1920, 0, 4480, 1440)], &snapshot));
        assert!(same_layout(&[], &[]));
    }

    #[test]
    fn cursor_picks_monitor_by_rectangle() {
        let walls = [
            entry(rect(0, 0, 1920, 1080), Some("a.jpg")),
            entry(rect(1920, 0, 3840, 1080), Some("b.jpg")),
            entry(rect(-1280, 0, 0, 1024), None),
        ];
        assert_eq!(monitor_at(&walls, 0, 0), Some(0));
        assert_eq!(monitor_at(&walls, 1919, 1079), Some(0));
        // правый край — уже соседний монитор, нижний — вне экрана
        assert_eq!(monitor_at(&walls, 1920, 500), Some(1));
        assert_eq!(monitor_at(&walls, 100, 1080), None);
        // монитор слева от главного (отрицательные координаты)
        assert_eq!(monitor_at(&walls, -1, 10), Some(2));
        assert_eq!(monitor_at(&walls, -1280, 1023), Some(2));
        assert_eq!(monitor_at(&walls, -1281, 10), None);
        assert_eq!(monitor_at(&[], 5, 5), None);
    }

    #[test]
    fn known_path_prefers_programs_own_copy() {
        let known = [PathBuf::from("C:\\hora\\cache\\wallhaven-ab12.jpg")];
        // Windows помнит картинку в избранном, а программа знает её в кэше — берём путь программы
        assert_eq!(
            known_path(&known, PathBuf::from("C:\\hora\\favorites\\Wallhaven-AB12.jpg")),
            known[0]
        );
        // незнакомая картинка остаётся как есть
        let other = PathBuf::from("D:\\фото\\море.png");
        assert_eq!(known_path(&known, other.clone()), other);
        assert_eq!(known_path(&[], other.clone()), other);
    }

    #[test]
    fn current_after_change_on_one_monitor() {
        let (a, b) = (rect(0, 0, 1920, 1080), rect(1920, 0, 3840, 1080));
        let walls = [
            entry(a, Some("C:\\cache\\a.jpg")),
            entry(b, Some("C:\\fav\\b.jpg")),
            entry(rect(0, 1080, 1920, 2160), None),
        ];
        let known = [PathBuf::from("C:\\cache\\b.jpg")];
        let set_now = [PathBuf::from("C:\\cache\\b.jpg")];
        // обои всех мониторов (без пустых), путь — тот, что знает программа
        assert_eq!(
            current_after_partial(&walls, &known, &set_now),
            vec![PathBuf::from("C:\\cache\\a.jpg"), PathBuf::from("C:\\cache\\b.jpg")]
        );
        // Windows ничего не сказала — хотя бы только что поставленные
        assert_eq!(current_after_partial(&[], &known, &set_now), set_now.to_vec());
        assert_eq!(current_after_partial(&[entry(a, None)], &known, &set_now), set_now.to_vec());
    }

    #[test]
    fn names_for_status_line() {
        assert_eq!(names_of(&[PathBuf::from("C:\\cache\\a.jpg")]), "a.jpg");
        assert_eq!(
            names_of(&[PathBuf::from("C:\\cache\\a.jpg"), PathBuf::from("D:\\фото\\море.png")]),
            "a.jpg, море.png"
        );
        assert_eq!(names_of(&[]), "");
    }

    #[test]
    fn wallpaper_timer_fires_change_only_when_period_passed() {
        // период 30 минут
        assert_eq!(wall_due_action(30, 1800, false), WallDue::Change);
        assert_eq!(wall_due_action(30, 100_000, false), WallDue::Change);
        // таймер сработал чуть раньше срока (до 5 с) — это всё ещё «пора»
        assert_eq!(wall_due_action(30, 1795, false), WallDue::Change);
        assert_eq!(wall_due_action(30, 1794, false), WallDue::Wait);
        assert_eq!(wall_due_action(30, 0, false), WallDue::Wait);
        // период длиннее суток: таймер Windows сработал через сутки, а ждать ещё два дня
        assert_eq!(wall_due_action(4320, 86_400, false), WallDue::Wait);
        assert_eq!(wall_due_action(4320, 4320 * 60, false), WallDue::Change);
    }

    #[test]
    fn manually_chosen_video_is_not_rotated() {
        assert_eq!(wall_due_action(30, 1800, true), WallDue::Restart);
        // пока период не прошёл — просто ждём, как и с картинками
        assert_eq!(wall_due_action(30, 10, true), WallDue::Wait);
    }

    #[test]
    fn clock_is_checked_twice_after_wallpaper_change() {
        // первая проверка — нужна вторая; вторая — последняя, счётчик готов к следующей смене
        assert_eq!(after_wp_step(0), (1, true));
        assert_eq!(after_wp_step(1), (0, false));
        // счётчик сбился (не должен, но) — проверки не идут без конца
        assert_eq!(after_wp_step(7), (0, false));
    }

    #[test]
    fn schedule_slot_change() {
        // утром и вечером — общие категории (природа), днём и ночью — космос
        let cfg = Config {
            schedule: true,
            schedule_hours: "6,12,18,23".into(),
            topics: "nature".into(),
            topics_slot: [String::new(), "space".into(), String::new(), "space".into()],
            ..Config::default()
        };
        // утро → день: категории другие — пора подобрать обои
        assert_eq!(slot_changed(&cfg, 11, 12), Some(1));
        // внутри одного времени суток ничего не происходит
        assert_eq!(slot_changed(&cfg, 12, 13), None);
        assert_eq!(slot_changed(&cfg, 12, 12), None);
        // день → вечер: у вечера своих категорий нет — берутся общие, они другие
        assert_eq!(slot_changed(&cfg, 17, 18), Some(2));
        // программа спала с дня до ночи: время суток другое, а категории те же — обои не трогаем
        assert_eq!(slot_changed(&cfg, 13, 23), None);
        // расписание выключено или автосмена на паузе
        let off = Config {
            schedule: false,
            ..cfg.clone()
        };
        assert_eq!(slot_changed(&off, 11, 12), None);
        let paused = Config { paused: true, ..cfg };
        assert_eq!(slot_changed(&paused, 11, 12), None);
    }
}
