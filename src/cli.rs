// Командная строка: что программа должна сделать при этом запуске.
//
// Один и тот же exe умеет быть установщиком, помощником обновления, процессом живых обоев и самой
// программой. `parse` только решает, какой это запуск (ничего не делая), `run` — выполняет.
use crate::config::{Config, Lang};
use crate::util::log;
use crate::{clock, crash, live, setup, update, util, wallpaper, weather, winproc};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::RECT;

/// Что делать при этом запуске.
#[derive(Debug, PartialEq)]
pub(crate) enum Command {
    /// `--uninstall` — удалить программу («Параметры → Приложения»)
    Uninstall,
    /// `--silent [--all-users]` — тихая установка (для winget)
    SilentInstall { all_users: bool },
    /// `--update-coordinator <exe> <pid>` — заменить программу новой версией (см. update.rs)
    UpdateCoordinator { target: PathBuf, pid: u32 },
    /// `--update-selftest` — проверка обновления целиком без окна
    UpdateSelftest,
    /// `--update-apply-admin` — замена файла с правами администратора
    UpdateApplyAdmin,
    /// `--uninstall-system` — удаление копии «для всех» с правами администратора
    UninstallSystem,
    /// `--install-all` — установка «для всех» с правами администратора
    InstallElevated,
    /// файл называется HoraSetup.exe (или похоже) — показать установщик
    Setup,
    /// `--live <pid>` — процесс живых обоев; pid — главная программа
    Live { parent_pid: u32 },
    /// `--render-test …` — нарисовать часы в файл (проверка дизайна)
    RenderTest(RenderTest),
    /// `--fetch-test …` — скачать картинку без установки обоев
    FetchTest(FetchTest),
    /// `--crash-test panic|av` — проверка перехвата падений
    CrashTest(CrashKind),
    /// `--crash-url` — записать в файл ссылку для отчёта об ошибке
    CrashUrl,
    /// обычный запуск; `--after-crash <pid>` — перезапуск после падения (сначала ждём упавшую копию)
    Run { after_crash: Option<u32> },
}

/// `--render-test out.bmp [стиль] [язык] [ширина] [высота] [шрифт] [цвет] [halo]`
#[derive(Debug, PartialEq)]
pub(crate) struct RenderTest {
    out: PathBuf,
    style: Option<String>,
    lang: Option<String>,
    size: (i32, i32),
    font: Option<String>,
    color: Option<u32>, // шестнадцатеричное RRGGBB
    halo: bool,         // девятый аргумент halo — проверить ореол на пёстром фоне
}

/// `--fetch-test <категории> <папка> [wide]`
#[derive(Debug, PartialEq)]
pub(crate) struct FetchTest {
    topics: String,
    dir: PathBuf,
    wide: bool, // подбор для единых обоев на все экраны
}

#[derive(Debug, PartialEq)]
pub(crate) enum CrashKind {
    Panic,
    AccessViolation,
}

/// Разобрать командную строку (args[0] — сама программа). Ничего не запускает и не читает,
/// кроме вопроса «это установщик?» — его задаёт только тогда, когда ключи не решили дело раньше.
///
/// Порядок такой, чтобы итог не зависел от случайного соседства ключей:
/// 1. Служебный ключ ПЕРВЫМ аргументом (и точно как написано) решает всё. Такие запуски программа
///    делает сама — помощник обновления, шаги с правами администратора, перезапуск после падения, —
///    и ничто дальше в строке их не отменяет: ни `--silent`, ни `--uninstall`. `--silent` рядом с
///    ними — только уточнение «без окон» (его читает setup.rs).
/// 2. Иначе — ключи установки (`--uninstall`, `--silent`, `--all-users`): они узнаются в любом месте
///    строки и в любом регистре; удаление важнее тихой установки. Служебный ключ не на первом
///    месте — просто незнакомое слово.
/// 3. Иначе — установщик (если файл назван как установщик) или режимы самой программы.
pub(crate) fn parse(args: &[String], is_setup_exe: impl FnOnce() -> bool) -> Command {
    let has = |f: &str| args.iter().skip(1).any(|a| a.eq_ignore_ascii_case(f));
    let first = args.get(1).map(|s| s.as_str());
    let text = |i: usize| args.get(i).cloned();
    let pid = |i: usize| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(0u32);

    match first {
        Some("--update-coordinator") => {
            return Command::UpdateCoordinator {
                target: args.get(2).map(PathBuf::from).unwrap_or_default(),
                pid: pid(3),
            }
        }
        Some("--update-selftest") => return Command::UpdateSelftest,
        Some("--update-apply-admin") => return Command::UpdateApplyAdmin,
        Some("--uninstall-system") => return Command::UninstallSystem,
        Some("--install-all") => return Command::InstallElevated,
        // перезапуск после падения — это всегда сама программа, даже если файл назван как установщик
        Some("--after-crash") => return Command::Run { after_crash: Some(pid(2)) },
        _ => {}
    }
    if has("--uninstall") {
        return Command::Uninstall;
    }
    if has("--silent") {
        return Command::SilentInstall {
            all_users: has("--all-users"),
        };
    }
    if is_setup_exe() {
        return Command::Setup;
    }
    match first {
        Some("--live") => Command::Live { parent_pid: pid(2) },
        Some("--render-test") => Command::RenderTest(RenderTest {
            out: PathBuf::from(text(2).unwrap_or_else(|| "clock-test.bmp".into())),
            style: text(3),
            lang: text(4),
            size: (
                args.get(5).and_then(|v| v.parse().ok()).unwrap_or(1920),
                args.get(6).and_then(|v| v.parse().ok()).unwrap_or(1080),
            ),
            font: text(7),
            color: args.get(8).and_then(|v| u32::from_str_radix(v, 16).ok()),
            halo: args.get(9).map(|s| s == "halo").unwrap_or(false),
        }),
        Some("--fetch-test") => Command::FetchTest(FetchTest {
            topics: text(2).unwrap_or_default(),
            dir: PathBuf::from(text(3).unwrap_or_else(|| ".".into())),
            wide: args.get(4).map(|s| s == "wide").unwrap_or(false),
        }),
        // без понятного второго слова это обычный запуск
        Some("--crash-test") => match args.get(2).map(|s| s.as_str()) {
            Some("panic") => Command::CrashTest(CrashKind::Panic),
            Some("av") => Command::CrashTest(CrashKind::AccessViolation),
            _ => Command::Run { after_crash: None },
        },
        Some("--crash-url") => Command::CrashUrl,
        // неизвестные ключи не мешают запуску
        _ => Command::Run { after_crash: None },
    }
}

/// Можно ли при этом запуске вести журнал? elevated — «процесс работает с правами администратора?»
/// (спрашиваем, только когда это важно).
///
/// Установка, удаление и обновление с правами администратора журнал не ведут: он лежит в папке
/// пользователя, а открывать на запись файл, который обычный пользователь может подменить (ссылкой
/// на системный файл), с правами администратора нельзя. Причину неудачи такой запуск сообщает
/// кодом выхода или окном. Сама программа и её проверки журнал ведут всегда.
fn journal_allowed(cmd: &Command, elevated: impl FnOnce() -> bool) -> bool {
    match cmd {
        // эти шаги программа запускает только с правами администратора
        Command::UpdateApplyAdmin | Command::UninstallSystem | Command::InstallElevated => false,
        // а эти бывают и с правами: winget или администратор в своей консоли, выключенный UAC
        Command::Uninstall | Command::SilentInstall { .. } | Command::Setup | Command::UpdateCoordinator { .. } => !elevated(),
        _ => true,
    }
}

/// Выполнить то, что просит командная строка. Возврат из функции — конец работы программы.
pub(crate) fn run(args: &[String]) {
    let cmd = parse(args, setup::is_setup_exe);
    if !journal_allowed(&cmd, util::elevated) {
        util::set_log(false);
    }
    match cmd {
        // установка и удаление (HoraSetup.exe, «Параметры → Приложения»)
        Command::Uninstall => setup::uninstall(),
        Command::SilentInstall { all_users } => std::process::exit(setup::silent_install(all_users)),
        Command::UpdateCoordinator { target, pid } => {
            // Помощник пишет причину неудачи в журнал самой программы (её папку данных находим по
            // пути к заменяемому exe). С правами администратора (журнал уже выключен выше) или без
            // папки данных — молчит.
            match util::data_dir_of(&target) {
                Some(dir) if !util::elevated() => util::set_log_dir(dir),
                _ => util::set_log(false),
            }
            std::process::exit(update::coordinator(target, pid))
        }
        Command::UpdateSelftest => std::process::exit(update_selftest()),
        // у трёх шагов с правами администратора журнал выключен выше (journal_allowed)
        Command::UpdateApplyAdmin => std::process::exit(update::apply_admin()),
        Command::UninstallSystem => std::process::exit(setup::uninstall_system()),
        Command::InstallElevated => std::process::exit(setup::install_elevated()),
        Command::Setup => setup::run(),
        program => run_program(program),
    }
}

/// Запуски, которым нужна папка программы: живые обои, проверки и сама программа.
fn run_program(cmd: Command) {
    // перезапуск после падения: сначала дождаться, пока упавшая копия завершится
    if let Command::Run { after_crash: Some(pid) } = cmd {
        crash::wait_for(pid);
    }
    let dir = util::app_dir();
    let cfg_path = dir.join("config.ini");
    let after_crash = match cmd {
        // процесс живых обоев: рисует эффекты и видео, настройки получает от главной программы
        Command::Live { parent_pid } => {
            crash::install(false);
            return live::child_main(parent_pid);
        }
        Command::RenderTest(t) => std::process::exit(render_test(&cfg_path, t)),
        Command::FetchTest(t) => std::process::exit(fetch_test(&cfg_path, t)),
        other => {
            crash::install(true);
            match other {
                Command::CrashTest(CrashKind::Panic) => panic!("проверка перехвата падений"),
                Command::CrashTest(CrashKind::AccessViolation) => {
                    // SAFETY: эта запись некорректна нарочно — по адресу 8 писать нельзя. Так по ключу
                    // `--crash-test av` проверяется, что перехватчик падений (crash::install выше) ловит
                    // нарушение доступа; процесс на этом и заканчивается. write_volatile — чтобы
                    // компилятор не выбросил «бессмысленную» запись.
                    unsafe { std::ptr::write_volatile(8 as *mut u32, 1) };
                    false
                }
                Command::CrashUrl => {
                    let _ = std::fs::write(dir.join("crash-url.txt"), crash::issue_url());
                    return;
                }
                Command::Run { after_crash } => after_crash.is_some(),
                _ => false, // остальные запуски разобраны выше
            }
        }
    };
    winproc::run(&dir, &cfg_path, after_crash);
}

/// Проверка обновления целиком без окна: найти, скачать, проверить подпись, заменить себя.
/// Возвращает код выхода: 0 — замена запущена, 1 — уже последняя версия, 2 и 3 — ошибки.
fn update_selftest() -> i32 {
    // как кнопка «Обновить»: найденную версию перед установкой перепроверяем (freshest)
    match update::check() {
        Ok(Some(found)) => {
            let r = update::freshest(found);
            match update::download(&r).and_then(|e| update::start(&e)) {
                Ok(()) => {
                    log(&format!("обновление {}: скачано, подпись верна, замена запущена", r.version));
                    0
                }
                Err(e) => {
                    log(&format!("обновление {}: {e}", r.version));
                    2
                }
            }
        }
        Ok(None) => {
            log("обновление: уже последняя версия");
            1
        }
        Err(e) => {
            log(&format!("обновление: {e}"));
            3
        }
    }
}

/// Слово на месте стиля в `--render-test`: нарисовать виджет погоды вместо часов.
const RENDER_WEATHER: &str = "weather";

/// Режим проверки дизайна: рисует часы (или погоду) в картинку. Возвращает код выхода.
fn render_test(cfg_path: &Path, t: RenderTest) -> i32 {
    let mut cfg = Config::load(cfg_path);
    // «weather» на месте стиля — не стиль часов, а просьба нарисовать виджет погоды
    let weather_widget = t.style.as_deref() == Some(RENDER_WEATHER);
    // Слова стиля и языка — те же, что в config.ini, но здесь регистр важен (так было всегда).
    // Незнакомое слово (и «weather» тоже) — вариант «для незнакомых»: стиль hero, русский язык.
    if let Some(s) = t.style {
        cfg.style = s.parse().unwrap_or_default();
    }
    if let Some(l) = t.lang {
        cfg.lang = l.parse().unwrap_or_default();
    }
    if let Some(f) = t.font {
        cfg.font = f;
    }
    if let Some(c) = t.color {
        cfg.color = c;
    }
    if t.halo {
        cfg.halo = true;
        cfg.shadow = true;
    }
    // стиль «weather» — виджет погоды на примерных данных
    let sample = weather::Weather {
        temp: -3.4,
        feels: -7.2,
        humidity: 81.0,
        wind: 4.1,
        code: 3,
        is_day: true,
        days: (0..4)
            .map(|i| weather::Day {
                dow: (5 + i) % 7,
                tmax: [-1.0, 0.4, 2.2, 1.0][i],
                tmin: [-6.0, -4.3, -3.1, -5.0][i],
            })
            .collect(),
        fetched: (14, 30),
    };
    let wx = if weather_widget {
        if cfg.weather_city.is_empty() {
            cfg.weather_city = if cfg.lang == Lang::En {
                "Berlin, Germany".into()
            } else {
                "Берлин, Германия".into()
            };
        }
        Some(&sample)
    } else {
        None
    };
    if clock::render_test(&cfg, &t.out, t.size, wx) {
        0
    } else {
        1
    }
}

/// Проверка загрузки без установки обоев: итог пишется в result.txt в указанной папке. Возвращает код выхода.
fn fetch_test(cfg_path: &Path, t: FetchTest) -> i32 {
    let mut cfg = Config::load(cfg_path);
    cfg.topics = t.topics;
    let dir = t.dir;
    let _ = std::fs::create_dir_all(&dir);
    let dirs = wallpaper::Dirs {
        cache: dir.clone(),
        folder: dir.clone(),
        favorites: dir.clone(),
        banned: Vec::new(),
    };
    let rects: Vec<RECT> = clock::monitors().iter().map(|m| m.rect).collect();
    let screen = fetch_screen(&rects, t.wide).unwrap_or_else(|| {
        // список мониторов пуст (такого быть не должно) — берём основной экран, как при обычной смене обоев
        let (r, _) = clock::primary_monitor();
        (r.right - r.left, r.bottom - r.top)
    });
    let r = wallpaper::from_wallhaven(&cfg, &dirs, screen, t.wide, &mut util::Rng::new());
    let text = match &r {
        Ok(p) => format!("OK {}", p.display()),
        Err(e) => format!("ERR {e}"),
    };
    let _ = std::fs::write(dir.join("result.txt"), text);
    if r.is_ok() {
        0
    } else {
        1
    }
}

/// Размер экрана, под который подбирать картинку: первый (основной) монитор или, для единых обоев,
/// общий прямоугольник всех мониторов. None — мониторов в списке нет.
fn fetch_screen(rects: &[RECT], wide: bool) -> Option<(i32, i32)> {
    let first = rects.first()?;
    if !wide {
        return Some((first.right - first.left, first.bottom - first.top));
    }
    let start = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let (l, t, r, b) = rects
        .iter()
        .fold(start, |a, m| (a.0.min(m.left), a.1.min(m.top), a.2.max(m.right), a.3.max(m.bottom)));
    Some((r - l, b - t))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(line: &[&str]) -> Command {
        cmd_in("Hora.exe", line, false)
    }

    fn cmd_in(exe: &str, line: &[&str], setup_exe: bool) -> Command {
        let args: Vec<String> = std::iter::once(exe).chain(line.iter().copied()).map(String::from).collect();
        parse(&args, || setup_exe)
    }

    const RUN: Command = Command::Run { after_crash: None };

    #[test]
    fn plain_start() {
        assert_eq!(cmd(&[]), RUN);
        // без единого аргумента (даже без имени программы) — тоже обычный запуск
        assert_eq!(parse(&[], || false), RUN);
        // файл установщика без ключей показывает установщик
        assert_eq!(cmd_in("HoraSetup.exe", &[], true), Command::Setup);
    }

    // неизвестные ключи запуску не мешают
    #[test]
    fn unknown_keys_are_ignored() {
        assert_eq!(cmd(&["--nonsense"]), RUN);
        assert_eq!(cmd(&["/?", "что-то", "ещё"]), RUN);
        assert_eq!(cmd(&["--update"]), RUN); // похоже на настоящий ключ, но не он
        assert_eq!(cmd_in("HoraSetup.exe", &["--nonsense"], true), Command::Setup);
    }

    // ключи установки и удаления: в любом месте и в любом регистре
    #[test]
    fn install_keys_any_order_any_case() {
        assert_eq!(cmd(&["--uninstall"]), Command::Uninstall);
        assert_eq!(cmd(&["--UnInstall"]), Command::Uninstall);
        assert_eq!(cmd(&["что-то", "--uninstall"]), Command::Uninstall);
        assert_eq!(cmd(&["--silent"]), Command::SilentInstall { all_users: false });
        assert_eq!(cmd(&["--SILENT"]), Command::SilentInstall { all_users: false });
        assert_eq!(cmd(&["--silent", "--all-users"]), Command::SilentInstall { all_users: true });
        assert_eq!(cmd(&["--all-users", "--silent"]), Command::SilentInstall { all_users: true });
        assert_eq!(cmd(&["--All-Users", "--Silent"]), Command::SilentInstall { all_users: true });
        // --all-users без --silent ничего не значит
        assert_eq!(cmd(&["--all-users"]), RUN);
        // удаление важнее тихой установки, где бы ни стояло
        assert_eq!(cmd(&["--silent", "--uninstall"]), Command::Uninstall);
        assert_eq!(cmd(&["--uninstall", "--silent", "--all-users"]), Command::Uninstall);
        // и важнее режимов самой программы
        assert_eq!(cmd(&["--live", "--uninstall"]), Command::Uninstall);
        // а служебный ключ на первом месте не отменяет ничто (см. service_key_first_is_never_overridden)
        assert_eq!(cmd(&["--install-all", "--uninstall"]), Command::InstallElevated);
    }

    /// Служебный запуск: командная строка и что из неё должно получиться.
    type ServiceLine = (&'static [&'static str], fn() -> Command);

    fn service_lines() -> [ServiceLine; 6] {
        [
            (&["--update-coordinator", "C:\\Hora\\Hora.exe", "42"], || {
                Command::UpdateCoordinator {
                    target: PathBuf::from("C:\\Hora\\Hora.exe"),
                    pid: 42,
                }
            }),
            (&["--update-selftest"], || Command::UpdateSelftest),
            (&["--update-apply-admin"], || Command::UpdateApplyAdmin),
            (&["--uninstall-system"], || Command::UninstallSystem),
            (&["--install-all"], || Command::InstallElevated),
            (&["--after-crash", "7"], || Command::Run { after_crash: Some(7) }),
        ]
    }

    // Служебный ключ на первом месте решает всё: что бы ни стояло дальше (в любом порядке и
    // регистре) и как бы ни назывался файл, запуск остаётся тем же.
    #[test]
    fn service_key_first_is_never_overridden() {
        let tails: [&[&str]; 14] = [
            &[],
            &["--silent"],
            &["--SILENT"],
            &["--uninstall"],
            &["--UnInstall"],
            &["--all-users"],
            &["--silent", "--all-users"],
            &["--all-users", "--silent"],
            &["--uninstall", "--silent"],
            &["--silent", "--uninstall", "--all-users"],
            &["--install-all"],
            &["--uninstall-system", "--silent"],
            &["--live", "5"],
            &["что-то", "ещё"],
        ];
        for (line, want) in service_lines() {
            for tail in tails {
                let full = [line, tail].concat();
                for exe in ["Hora.exe", "HoraSetup.exe"] {
                    let args: Vec<String> = std::iter::once(exe).chain(full.iter().copied()).map(String::from).collect();
                    // и вопрос «это установщик?» при служебном запуске не задаётся вовсе
                    let got = parse(&args, || panic!("вопрос про установщик задан зря: {args:?}"));
                    assert_eq!(got, want(), "{exe} {full:?}");
                }
            }
        }
        // как программа запускает сама себя (setup.rs, update.rs)
        assert_eq!(cmd(&["--install-all", "--silent"]), Command::InstallElevated);
        assert_eq!(cmd(&["--uninstall-system", "--silent"]), Command::UninstallSystem);
        assert_eq!(
            cmd_in("HoraSetup.exe", &["--install-all", "--silent"], true),
            Command::InstallElevated
        );
    }

    // Служебный ключ НЕ на первом месте — просто незнакомое слово: дело решают ключи установки,
    // и итог не зависит ни от порядка, ни от регистра.
    #[test]
    fn service_key_elsewhere_is_just_a_word() {
        let silent = |all_users: bool| Command::SilentInstall { all_users };
        for (line, _) in service_lines() {
            let key = line[0];
            for s in ["--silent", "--SILENT", "--Silent"] {
                assert_eq!(cmd(&[s, key]), silent(false), "{s} {key}");
                assert_eq!(cmd(&[s, key, "--all-users"]), silent(true), "{s} {key}");
                assert_eq!(cmd(&["--all-users", s, key]), silent(true), "{s} {key}");
                assert_eq!(cmd(&["x", s, key]), silent(false), "{s} {key}");
                assert_eq!(cmd(&["x", key, s]), silent(false), "{s} {key}");
                // тихий режим — значит без окон: и у файла-установщика тоже
                assert_eq!(cmd_in("HoraSetup.exe", &[s, key], true), silent(false), "{s} {key}");
                assert_eq!(cmd_in("HoraSetup.exe", &["x", key, s], true), silent(false), "{s} {key}");
            }
            assert_eq!(cmd(&["--uninstall", key]), Command::Uninstall, "{key}");
            assert_eq!(cmd(&["x", key, "--UNINSTALL", "--silent"]), Command::Uninstall, "{key}");
            // без ключей установки — обычный запуск (или окно установщика)
            assert_eq!(cmd(&["x", key]), RUN, "{key}");
            assert_eq!(cmd_in("HoraSetup.exe", &["x", key], true), Command::Setup, "{key}");
            // служебный ключ узнаётся только точно как написано: в другом регистре это не он
            let upper = key.to_uppercase();
            assert_eq!(cmd(&[upper.as_str()]), RUN, "{upper}");
            assert_eq!(cmd(&[upper.as_str(), "--silent"]), silent(false), "{upper}");
            assert_eq!(cmd(&[upper.as_str(), "--uninstall"]), Command::Uninstall, "{upper}");
        }
    }

    // Все сочетания трёх ключей установки во всех порядках: удаление важнее тихой установки,
    // --all-users что-то значит только вместе с --silent.
    #[test]
    fn install_key_combinations() {
        let keys = ["--uninstall", "--silent", "--all-users"];
        let orders: [&[usize]; 16] = [
            &[],
            &[0],
            &[1],
            &[2],
            &[0, 1],
            &[1, 0],
            &[0, 2],
            &[2, 0],
            &[1, 2],
            &[2, 1],
            &[0, 1, 2],
            &[0, 2, 1],
            &[1, 0, 2],
            &[1, 2, 0],
            &[2, 0, 1],
            &[2, 1, 0],
        ];
        for order in orders {
            let line: Vec<&str> = order.iter().map(|i| keys[*i]).collect();
            let shout: Vec<String> = line.iter().map(|k| k.to_uppercase()).collect();
            let shout: Vec<&str> = shout.iter().map(|k| k.as_str()).collect();
            for setup_exe in [false, true] {
                let want = || {
                    if order.contains(&0) {
                        Command::Uninstall
                    } else if order.contains(&1) {
                        Command::SilentInstall {
                            all_users: order.contains(&2),
                        }
                    } else if setup_exe {
                        Command::Setup
                    } else {
                        RUN
                    }
                };
                assert_eq!(cmd_in("X.exe", &line, setup_exe), want(), "{line:?}");
                assert_eq!(cmd_in("X.exe", &shout, setup_exe), want(), "{shout:?}");
                // посторонние слова вокруг ничего не меняют
                let noisy: Vec<&str> = std::iter::once("x").chain(line.iter().copied()).chain(["y"]).collect();
                assert_eq!(cmd_in("X.exe", &noisy, setup_exe), want(), "{noisy:?}");
            }
        }
    }

    // Режимы самой программы (--live, проверки) ключам установки уступают: `--silent` — это всегда
    // «без окон», а не окно установщика.
    #[test]
    fn install_keys_win_over_program_modes() {
        let modes: [&[&str]; 5] = [
            &["--live", "5"],
            &["--render-test", "out.bmp"],
            &["--fetch-test", "nature", "dir"],
            &["--crash-test", "panic"],
            &["--crash-url"],
        ];
        for mode in modes {
            for setup_exe in [false, true] {
                let with = |tail: &[&str]| cmd_in("X.exe", &[mode, tail].concat(), setup_exe);
                assert_eq!(with(&["--silent"]), Command::SilentInstall { all_users: false }, "{mode:?}");
                assert_eq!(
                    with(&["--all-users", "--Silent"]),
                    Command::SilentInstall { all_users: true },
                    "{mode:?}"
                );
                assert_eq!(with(&["--uninstall"]), Command::Uninstall, "{mode:?}");
                assert_eq!(with(&["--silent", "--uninstall"]), Command::Uninstall, "{mode:?}");
            }
        }
    }

    // Журнал: с правами администратора установка, удаление и обновление его не ведут.
    #[test]
    fn journal_is_off_for_admin_steps() {
        let coordinator = || Command::UpdateCoordinator {
            target: PathBuf::from("C:\\Hora\\Hora.exe"),
            pid: 1,
        };
        // шаги, которые программа запускает с правами администратора, — всегда без журнала,
        // и про права при этом даже не спрашиваем
        for step in [Command::UpdateApplyAdmin, Command::UninstallSystem, Command::InstallElevated] {
            assert!(!journal_allowed(&step, || panic!("спрашивать незачем")), "{step:?}");
        }
        // установка, удаление и помощник обновления: с правами администратора — без журнала
        for cmd in [
            Command::Uninstall,
            Command::SilentInstall { all_users: true },
            Command::SilentInstall { all_users: false },
            Command::Setup,
            coordinator(),
        ] {
            assert!(!journal_allowed(&cmd, || true), "{cmd:?} с правами администратора");
            assert!(journal_allowed(&cmd, || false), "{cmd:?} без прав");
        }
        // сама программа и её проверки журнал ведут всегда
        for cmd in [
            RUN,
            Command::Run { after_crash: Some(5) },
            Command::Live { parent_pid: 5 },
            Command::UpdateSelftest,
            Command::CrashUrl,
            Command::CrashTest(CrashKind::Panic),
        ] {
            assert!(journal_allowed(&cmd, || panic!("спрашивать незачем")), "{cmd:?}");
        }
    }

    // служебные ключи — только первым аргументом и точно как написано
    #[test]
    fn service_keys_first_and_exact() {
        assert_eq!(
            cmd(&["--update-coordinator", "C:\\Hora\\Hora.exe", "4242"]),
            Command::UpdateCoordinator {
                target: PathBuf::from("C:\\Hora\\Hora.exe"),
                pid: 4242
            }
        );
        // без пути и номера процесса — пустой путь и 0 (как раньше)
        assert_eq!(
            cmd(&["--update-coordinator"]),
            Command::UpdateCoordinator {
                target: PathBuf::new(),
                pid: 0
            }
        );
        assert_eq!(
            cmd(&["--update-coordinator", "x", "не число"]),
            Command::UpdateCoordinator {
                target: PathBuf::from("x"),
                pid: 0
            }
        );
        assert_eq!(cmd(&["--update-selftest"]), Command::UpdateSelftest);
        assert_eq!(cmd(&["--update-apply-admin"]), Command::UpdateApplyAdmin);
        assert_eq!(cmd(&["--uninstall-system"]), Command::UninstallSystem);
        assert_eq!(cmd(&["--install-all"]), Command::InstallElevated);
        // не первым или в другом регистре — не считается
        assert_eq!(cmd(&["x", "--update-selftest"]), RUN);
        assert_eq!(cmd(&["--Update-Selftest"]), RUN);
        assert_eq!(cmd(&["--INSTALL-ALL"]), RUN);
        assert_eq!(cmd(&["x", "--live", "5"]), RUN);
    }

    // служебные ключи сильнее имени файла: установщик сам запускает себя с ними
    #[test]
    fn service_keys_win_over_setup_name() {
        assert_eq!(cmd_in("HoraSetup.exe", &["--install-all"], true), Command::InstallElevated);
        assert_eq!(cmd_in("HoraSetup.exe", &["--uninstall-system"], true), Command::UninstallSystem);
        assert_eq!(cmd_in("HoraSetup.exe", &["--update-apply-admin"], true), Command::UpdateApplyAdmin);
        assert_eq!(
            cmd_in("HoraSetup.exe", &["--silent"], true),
            Command::SilentInstall { all_users: false }
        );
        assert_eq!(
            cmd_in("HoraSetup.exe", &["--after-crash", "7"], true),
            Command::Run { after_crash: Some(7) }
        );
        // а режимы самой программы у файла-установщика не работают
        assert_eq!(cmd_in("HoraSetup.exe", &["--live", "5"], true), Command::Setup);
        assert_eq!(cmd_in("HoraSetup.exe", &["--render-test"], true), Command::Setup);
        assert_eq!(cmd_in("HoraSetup.exe", &["--crash-url"], true), Command::Setup);
    }

    // «это установщик?» спрашиваем, только если ключи не решили дело раньше
    #[test]
    fn setup_question_is_asked_only_when_needed() {
        let args = |line: &[&str]| -> Vec<String> { line.iter().map(|s| s.to_string()).collect() };
        for key in ["--uninstall", "--silent", "--install-all", "--after-crash"] {
            parse(&args(&["Hora.exe", key]), || panic!("вопрос про установщик задан зря: {key}"));
        }
        let mut asked = false;
        parse(&args(&["Hora.exe", "--live"]), || {
            asked = true;
            false
        });
        assert!(asked);
    }

    #[test]
    fn after_crash_and_live() {
        assert_eq!(cmd(&["--after-crash", "1234"]), Command::Run { after_crash: Some(1234) });
        // номер процесса не указан или не число — ждать некого (0), но запуск всё равно «после падения»
        assert_eq!(cmd(&["--after-crash"]), Command::Run { after_crash: Some(0) });
        assert_eq!(cmd(&["--after-crash", "abc"]), Command::Run { after_crash: Some(0) });
        assert_eq!(cmd(&["--live", "77"]), Command::Live { parent_pid: 77 });
        assert_eq!(cmd(&["--live"]), Command::Live { parent_pid: 0 });
    }

    #[test]
    fn render_test_args() {
        let all = cmd(&["--render-test", "out.bmp", "pixel", "en", "2560", "1440", "Jura", "ff8800", "halo"]);
        let expect = RenderTest {
            out: PathBuf::from("out.bmp"),
            style: Some("pixel".into()),
            lang: Some("en".into()),
            size: (2560, 1440),
            font: Some("Jura".into()),
            color: Some(0xFF8800),
            halo: true,
        };
        assert_eq!(all, Command::RenderTest(expect));
        // всё, что не указано или не разобралось, — по умолчанию
        let out = PathBuf::from("clock-test.bmp");
        let none = RenderTest {
            out,
            style: None,
            lang: None,
            size: (1920, 1080),
            font: None,
            color: None,
            halo: false,
        };
        assert_eq!(cmd(&["--render-test"]), Command::RenderTest(none));
        let Command::RenderTest(bad) = cmd(&["--render-test", "o.bmp", "hero", "ru", "широко", "-", "auto", "не цвет", "HALO"])
        else {
            panic!("ожидался --render-test");
        };
        assert_eq!((bad.size, bad.color, bad.halo), ((1920, 1080), None, false));
    }

    #[test]
    fn fetch_test_args() {
        assert_eq!(
            cmd(&["--fetch-test", "nature,space", "C:\\tmp\\w", "wide"]),
            Command::FetchTest(FetchTest {
                topics: "nature,space".into(),
                dir: PathBuf::from("C:\\tmp\\w"),
                wide: true
            })
        );
        assert_eq!(
            cmd(&["--fetch-test"]),
            Command::FetchTest(FetchTest {
                topics: String::new(),
                dir: PathBuf::from("."),
                wide: false
            })
        );
        assert_eq!(
            cmd(&["--fetch-test", "cars", "d", "Wide"]),
            Command::FetchTest(FetchTest {
                topics: "cars".into(),
                dir: PathBuf::from("d"),
                wide: false
            })
        );
    }

    #[test]
    fn crash_keys() {
        assert_eq!(cmd(&["--crash-test", "panic"]), Command::CrashTest(CrashKind::Panic));
        assert_eq!(cmd(&["--crash-test", "av"]), Command::CrashTest(CrashKind::AccessViolation));
        // без понятного второго слова — обычный запуск
        assert_eq!(cmd(&["--crash-test"]), RUN);
        assert_eq!(cmd(&["--crash-test", "boom"]), RUN);
        assert_eq!(cmd(&["--crash-url"]), Command::CrashUrl);
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    // размер экрана для --fetch-test; пустой список мониторов не должен ронять программу
    #[test]
    fn fetch_screen_size() {
        assert_eq!(fetch_screen(&[], false), None);
        assert_eq!(fetch_screen(&[], true), None);
        let one = [rect(0, 0, 1920, 1080)];
        assert_eq!(fetch_screen(&one, false), Some((1920, 1080)));
        assert_eq!(fetch_screen(&one, true), Some((1920, 1080)));
        // второй монитор слева и выше основного: обычный подбор — под первый, «wide» — под общий прямоугольник
        let two = [rect(0, 0, 1920, 1080), rect(-2560, -360, 0, 1080)];
        assert_eq!(fetch_screen(&two, false), Some((1920, 1080)));
        assert_eq!(fetch_screen(&two, true), Some((4480, 1440)));
    }
}
