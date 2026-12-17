// Обновления: проверка новой версии, скачивание и установка.
use super::{spawn_worker, App, CRASH_BALLOON};
use crate::i18n::tr;
use crate::msg::{post_parcel, set_timer, T_TRIM, WM_UPDATE_CHECKED, WM_UPDATE_READY};
use crate::msg::{tell_ui, UiNews};
use crate::util::log;
use crate::{i18n, update};
use std::path::PathBuf;

/// Обновления: что сейчас происходит и о чём уже сообщали.
#[derive(Default)]
pub(super) struct Updates {
    state: UpdState,
    /// О какой версии уже показали уведомление — чтобы не повторять его каждый день.
    notified: String,
}

/// Обновления: что сейчас происходит.
#[derive(Clone, Debug, Default, PartialEq)]
enum UpdState {
    #[default]
    Idle,
    Checking,
    Latest,
    Available(update::Release),
    Downloading(String),
    Failed(String),
}

/// Что фоновый поток присылает окну после проверки: найденная версия (None — у нас последняя) или ошибка.
pub(crate) type CheckResult = Result<Option<update::Release>, String>;
/// Что фоновый поток присылает окну после скачивания: проверенный файл новой версии или ошибка.
pub(crate) type DownloadResult = Result<PathBuf, String>;

/// Можно ли начать проверку: пока идёт прошлая проверка или скачивание — нет.
fn can_check(upd: &UpdState) -> bool {
    !matches!(upd, UpdState::Checking | UpdState::Downloading(_))
}

/// Итог проверки обновлений: что теперь показывать и о какой версии сообщить уведомлением.
#[derive(Debug, PartialEq)]
struct Checked {
    state: UpdState,
    /// Версия для всплывающего уведомления (None — уведомлять не нужно).
    notify: Option<String>,
    /// Строка для журнала.
    log: Option<String>,
}

/// Разобрать результат проверки. `manual` — проверяли кнопкой: новую версию тогда и так видно в окне
/// (уведомление не нужно), а ошибку надо показать. `notified` — о какой версии уже сообщали:
/// об одной и той же версии уведомляем один раз, а не каждый день.
fn after_check(r: CheckResult, manual: bool, notified: &str) -> Checked {
    match r {
        Ok(Some(rel)) => Checked {
            notify: (!manual && notified != rel.version).then(|| rel.version.clone()),
            log: Some(format!("обновления: доступна версия {}", rel.version)),
            state: UpdState::Available(rel),
        },
        Ok(None) => Checked {
            state: UpdState::Latest,
            notify: None,
            log: None,
        },
        Err(e) => Checked {
            log: Some(format!("обновления: не удалось проверить: {e}")),
            // при фоновой проверке ошибку не показываем: нет сети — это не то, чем стоит беспокоить
            state: if manual { UpdState::Failed(e) } else { UpdState::Idle },
            notify: None,
        },
    }
}

/// Проверку не удалось даже начать (не создался фоновый поток). Нажали кнопку — человек ждёт ответа,
/// показываем ошибку. Фоновая проверка молчит, как и при любой другой своей неудаче: попробует завтра.
fn check_not_started(manual: bool) -> UpdState {
    if manual {
        UpdState::Failed(tr("не удалось запустить проверку").into())
    } else {
        UpdState::Idle
    }
}

/// Обновления в окне настроек: что написать и какие кнопки показать.
#[derive(Debug, PartialEq)]
pub(crate) struct UpdateView {
    /// Строка состояния.
    pub(crate) text: String,
    /// Найденная версия (есть — показываем «Обновить до …»).
    pub(crate) available: Option<String>,
    /// Идёт проверка или скачивание — кнопок нет.
    pub(crate) busy: bool,
    /// Строка состояния — сообщение об ошибке (красным).
    pub(crate) failed: bool,
}

/// Обновления для окна настроек. `en` — язык интерфейса.
fn view_of(upd: &UpdState, en: bool) -> UpdateView {
    let (text, available, busy): (String, Option<String>, bool) = match upd {
        UpdState::Idle => (tr("Обновления ещё не проверялись").into(), None, false),
        UpdState::Checking => (tr("Проверяю обновления…").into(), None, true),
        UpdState::Latest => (tr("У вас последняя версия").into(), None, false),
        UpdState::Available(r) => {
            let text = if en {
                format!("Version {} is available", r.version)
            } else {
                format!("Доступна версия {}", r.version)
            };
            (text, Some(r.version.clone()), false)
        }
        UpdState::Downloading(v) => {
            let text = if en {
                format!("Downloading and checking version {v}…")
            } else {
                format!("Скачиваю и проверяю версию {v}…")
            };
            (text, None, true)
        }
        UpdState::Failed(e) => (
            if en {
                format!("Update error: {e}")
            } else {
                format!("Ошибка обновления: {e}")
            },
            None,
            false,
        ),
    };
    UpdateView {
        text,
        available,
        busy,
        failed: matches!(upd, UpdState::Failed(_)),
    }
}

impl App {
    /// Спросить GitHub о новой версии (в фоне). manual — нажали кнопку (ошибку тогда показываем).
    pub(crate) fn start_update_check(&mut self, manual: bool) {
        if !can_check(&self.updates.state) {
            return;
        }
        // заодно убрать остатки прошлого обновления: при запуске их не трогают, пока им нет 10 минут,
        // а следующий запуск может быть через несколько дней
        update::cleanup();
        self.updates.state = UpdState::Checking;
        let hwnd = self.hwnd as usize;
        let spawned = spawn_worker(move || {
            let found: CheckResult = update::check();
            post_parcel(hwnd, WM_UPDATE_CHECKED, manual as usize, found);
        });
        if !spawned {
            self.updates.state = check_not_started(manual);
            log("обновления: не удалось запустить поток проверки");
        }
        tell_ui(UiNews::Refresh);
    }

    pub(crate) fn update_checked(&mut self, manual: bool, r: CheckResult) {
        let done = after_check(r, manual, &self.updates.notified);
        if let Some(line) = &done.log {
            log(line);
        }
        if let Some(version) = done.notify {
            let text = if i18n::en() {
                format!("Version {version}. Click to open the settings and update.")
            } else {
                format!("Версия {version}. Нажмите, чтобы открыть настройки и обновить.")
            };
            CRASH_BALLOON.store(false, std::sync::atomic::Ordering::Relaxed);
            self.balloon(tr("Доступна новая версия Hora"), &text);
            self.updates.notified = version;
        }
        self.updates.state = done.state;
        tell_ui(UiNews::Refresh);
        // проверка тянула из сети и разбирала ответ GitHub — вернём системе память, когда всё уляжется
        set_timer(self.hwnd, T_TRIM, 2000);
    }

    /// Скачать найденную версию, проверить подпись и поставить её.
    pub(crate) fn start_update_install(&mut self) {
        let UpdState::Available(rel) = self.updates.state.clone() else {
            return;
        };
        self.updates.state = UpdState::Downloading(rel.version.clone());
        let hwnd = self.hwnd as usize;
        let spawned = spawn_worker(move || {
            let rel = update::freshest(rel);
            let file: DownloadResult = update::download(&rel);
            post_parcel(hwnd, WM_UPDATE_READY, 0, file);
        });
        if !spawned {
            self.updates.state = UpdState::Failed(tr("неизвестная ошибка").into());
        }
        tell_ui(UiNews::Refresh);
    }

    /// Обновление скачано и проверено: запускаем замену и закрываемся (новая версия запустится сама).
    /// true — замена запущена, программе пора закрываться.
    pub(crate) fn update_ready(&mut self, r: DownloadResult) -> bool {
        match r.and_then(|exe| update::start(&exe)) {
            Ok(()) => {
                log("обновления: новая версия проверена, устанавливаю и перезапускаюсь");
                true
            }
            Err(e) => {
                log(&format!("обновления: не удалось обновить: {e}"));
                self.updates.state = UpdState::Failed(e);
                tell_ui(UiNews::Refresh);
                false
            }
        }
    }

    /// Обновления для окна настроек: текст, найденная версия, идёт ли работа, ошибка ли это.
    pub(crate) fn update_view(&self) -> UpdateView {
        view_of(&self.updates.state, i18n::en())
    }

    /// Найденная новая версия (None — не искали, не нашли или уже скачиваем).
    pub(crate) fn update_available(&self) -> Option<&update::Release> {
        match &self.updates.state {
            UpdState::Available(r) => Some(r),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> update::Release {
        update::Release {
            version: version.into(),
            exe_url: format!("https://example.com/{version}/Hora.exe"),
            sig_url: format!("https://example.com/{version}/Hora.exe.sig"),
            page: format!("https://example.com/{version}"),
        }
    }

    #[test]
    fn check_is_not_started_twice() {
        assert!(can_check(&UpdState::Idle));
        assert!(can_check(&UpdState::Latest));
        assert!(can_check(&UpdState::Available(release("1.2.3"))));
        assert!(can_check(&UpdState::Failed("нет сети".into())));
        // идёт проверка или скачивание — вторую проверку не начинаем
        assert!(!can_check(&UpdState::Checking));
        assert!(!can_check(&UpdState::Downloading("1.2.3".into())));
    }

    #[test]
    fn new_version_found_in_background_notifies_once() {
        let done = after_check(Ok(Some(release("1.2.3"))), false, "");
        assert_eq!(done.state, UpdState::Available(release("1.2.3")));
        assert_eq!(done.notify.as_deref(), Some("1.2.3"));
        assert!(done.log.unwrap().contains("1.2.3"));
        // на следующий день та же версия — уведомление не повторяем, но в окне она по-прежнему видна
        let again = after_check(Ok(Some(release("1.2.3"))), false, "1.2.3");
        assert_eq!(again.notify, None);
        assert_eq!(again.state, UpdState::Available(release("1.2.3")));
        // вышла ещё более новая — сообщаем снова
        let newer = after_check(Ok(Some(release("1.3.0"))), false, "1.2.3");
        assert_eq!(newer.notify.as_deref(), Some("1.3.0"));
    }

    #[test]
    fn manual_check_never_notifies() {
        // пользователь сам смотрит в окно — всплывающее уведомление лишнее
        let done = after_check(Ok(Some(release("1.2.3"))), true, "");
        assert_eq!(done.notify, None);
        assert_eq!(done.state, UpdState::Available(release("1.2.3")));
    }

    #[test]
    fn no_new_version() {
        for manual in [false, true] {
            let done = after_check(Ok(None), manual, "1.0.0");
            assert_eq!(
                done,
                Checked {
                    state: UpdState::Latest,
                    notify: None,
                    log: None
                }
            );
        }
    }

    #[test]
    fn check_error_is_shown_only_for_manual_check() {
        let auto = after_check(Err("нет сети".into()), false, "");
        assert_eq!(auto.state, UpdState::Idle, "фоновая проверка об ошибке молчит");
        assert_eq!(auto.notify, None);
        // но в журнал ошибка попадает в обоих случаях
        assert!(auto.log.unwrap().contains("нет сети"));
        let manual = after_check(Err("нет сети".into()), true, "");
        assert_eq!(manual.state, UpdState::Failed("нет сети".into()));
        assert!(manual.log.unwrap().contains("нет сети"));
    }

    // Поток проверки не создался. Раньше состояние молча возвращалось к «ещё не проверялись» —
    // после нажатия кнопки это выглядело так, будто она не работает.
    #[test]
    fn check_that_could_not_start_is_an_error_only_for_manual_check() {
        let manual = check_not_started(true);
        assert!(matches!(&manual, UpdState::Failed(e) if !e.is_empty()));
        let view = view_of(&manual, false);
        assert!(view.failed && !view.busy && view.available.is_none());
        // надпись — на языке системы: на машине сборки GitHub он английский
        assert!(view.text.contains(tr("не удалось запустить проверку")), "{}", view.text);
        // после такой ошибки кнопку можно нажать снова
        assert!(can_check(&manual));
        // фоновая проверка об этом молчит — как и об остальных своих неудачах
        assert_eq!(check_not_started(false), UpdState::Idle);
    }

    #[test]
    fn view_shows_version_and_progress() {
        for en in [false, true] {
            // найденная версия: она в тексте и отдельно (для кнопки «Обновить»), работа не идёт
            let v = view_of(&UpdState::Available(release("1.2.3")), en);
            assert!(v.text.contains("1.2.3"));
            assert_eq!(v.available.as_deref(), Some("1.2.3"));
            assert!(!v.busy && !v.failed);
            // скачивание: версия в тексте, кнопки нет, идёт работа
            let v = view_of(&UpdState::Downloading("1.2.3".into()), en);
            assert!(v.text.contains("1.2.3"));
            assert_eq!(v.available, None);
            assert!(v.busy && !v.failed);
            // ошибка: её текст виден целиком, и это именно ошибка (окно красит строку красным)
            let v = view_of(&UpdState::Failed("подпись не сошлась".into()), en);
            assert!(v.text.contains("подпись не сошлась"));
            assert_eq!((v.available, v.busy, v.failed), (None, false, true));
        }
        assert_eq!(
            view_of(&UpdState::Available(release("2.0.0")), true).text,
            "Version 2.0.0 is available"
        );
        assert_eq!(view_of(&UpdState::Available(release("2.0.0")), false).text, "Доступна версия 2.0.0");
        assert_eq!(view_of(&UpdState::Failed("x".into()), false).text, "Ошибка обновления: x");
        assert_eq!(
            view_of(&UpdState::Downloading("2.0.0".into()), true).text,
            "Downloading and checking version 2.0.0…"
        );
    }

    #[test]
    fn view_of_states_without_version() {
        // «идёт работа» — только пока проверяем; тексты у состояний разные и не пустые; ошибок нет
        let idle = view_of(&UpdState::Idle, false);
        let checking = view_of(&UpdState::Checking, false);
        let latest = view_of(&UpdState::Latest, false);
        assert_eq!((idle.available.clone(), idle.busy, idle.failed), (None, false, false));
        assert_eq!((checking.available.clone(), checking.busy, checking.failed), (None, true, false));
        assert_eq!((latest.available.clone(), latest.busy, latest.failed), (None, false, false));
        assert!(!idle.text.is_empty() && !checking.text.is_empty() && !latest.text.is_empty());
        assert!(idle.text != checking.text && checking.text != latest.text && idle.text != latest.text);
    }
}
