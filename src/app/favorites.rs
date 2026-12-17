// Избранное и чёрный список («больше не показывать»), а ещё «сохранить в мою папку».
use super::walls::MonWall;
use super::App;
use crate::msg::{tell_ui, UiNews};
use crate::util::log;
use crate::{util, wallpaper};
use std::path::{Path, PathBuf};

pub(crate) fn favorites_dir() -> PathBuf {
    util::app_dir().join("favorites")
}

pub(crate) fn blacklist_path() -> PathBuf {
    util::app_dir().join("blacklist.txt")
}

/// Избранное и чёрный список — как они прочитаны с диска в последний раз (см. App::refresh_lists).
#[derive(Default)]
pub(super) struct Lists {
    /// Что лежит в избранном (имена без расширения).
    fav_names: Vec<String>,
    /// Чёрный список.
    banned: Vec<String>,
    /// Скрытые последним нажатием — чтобы можно было вернуть.
    last_banned: Vec<String>,
    /// Файлы, убранные из избранного последним «Не показывать» (для «Вернуть»).
    banned_favs: Vec<PathBuf>,
}

impl Lists {
    /// Чёрный список — для подбора обоев.
    pub(super) fn banned(&self) -> &[String] {
        &self.banned
    }
}

/// Что «В избранное» делает с выбранными обоями.
#[derive(Debug, PartialEq)]
enum FavAction {
    /// Все уже в избранном — убираем.
    Remove,
    /// Хотя бы одной нет — добавляем недостающие.
    Add,
}

/// `in_fav` — про каждую из выбранных картинок: она уже в избранном? Ничего не выбрано — делать нечего.
fn fav_action(in_fav: &[bool]) -> Option<FavAction> {
    match in_fav {
        [] => None,
        all if all.iter().all(|f| *f) => Some(FavAction::Remove),
        _ => Some(FavAction::Add),
    }
}

/// Скопировать файлы в папку `dir` (создаётся, если её нет) под теми же именами. Файл, который и так
/// лежит в этой папке, не трогаем. Возвращает ошибки — готовыми строками для журнала.
fn copy_into(files: &[PathBuf], dir: &Path) -> Vec<String> {
    let mut errors = Vec::new();
    if let Err(e) = std::fs::create_dir_all(dir) {
        errors.push(format!("не удалось создать папку {}: {e}", dir.display()));
        return errors;
    }
    for src in files {
        let Some(name) = src.file_name() else { continue };
        let dst = dir.join(name);
        if wallpaper::same_file(&dst, src) {
            continue;
        }
        if let Err(e) = std::fs::copy(src, &dst) {
            errors.push(format!("не удалось скопировать {} в {}: {e}", src.display(), dir.display()));
        }
    }
    errors
}

/// Убрать картинку `cur` из папки избранного `fav`. Если обои стоят прямо из этой папки — файл
/// переносим в кэш (а не удаляем), чтобы у Windows и у часов он остался на месте; путь в `current`
/// при этом меняется на новый. Возвращает: был ли перенос (тогда надо сохранить состояние) и ошибки.
/// Пути сравниваются без учёта регистра: Windows и чтение папки могут назвать один файл по-разному,
/// и со строгим сравнением стоящая на столе картинка была бы удалена вместо переноса.
fn drop_favorite_in(fav: &Path, cache: &Path, current: &mut [PathBuf], cur: &Path) -> (bool, Vec<String>) {
    let (mut moved, mut errors) = (false, Vec::new());
    for f in wallpaper::find_by_key(fav, &wallpaper::key_of(cur)) {
        let res = if wallpaper::same_file(&f, cur) {
            let Some(name) = f.file_name() else { continue };
            let dst = cache.join(name);
            std::fs::rename(&f, &dst).map(|()| {
                for p in current.iter_mut().filter(|p| wallpaper::same_file(p, &f)) {
                    *p = dst.clone();
                }
                moved = true;
            })
        } else {
            std::fs::remove_file(&f)
        };
        if let Err(e) = res {
            errors.push(format!("не удалось убрать из избранного {}: {e}", f.display()));
        }
    }
    (moved, errors)
}

/// Дописать имена в чёрный список. None — все они там уже есть (например, нажали дважды,
/// пока подбираются новые обои): переписывать файл и менять обои ещё раз незачем.
fn add_banned(mut list: Vec<String>, keys: &[String]) -> Option<Vec<String>> {
    if keys.iter().all(|k| list.contains(k)) {
        return None;
    }
    for k in keys {
        if !list.contains(k) {
            list.push(k.clone());
        }
    }
    Some(list)
}

/// После «не нравится» на мониторе `i` (там стоит картинка с именем `key`): на каком мониторе менять обои.
/// Только на нём (его идентификатор); а если та же картинка стоит и на другом мониторе или
/// идентификатор неизвестен — на всех (None), иначе скрытая картинка осталась бы на столе.
fn ban_scope(walls: &[MonWall], i: usize, key: &str) -> Option<Vec<u16>> {
    let same_wall = |m: &MonWall| m.file.as_ref().is_some_and(|p| wallpaper::key_of(p) == key);
    let elsewhere = walls.iter().enumerate().any(|(j, m)| j != i && same_wall(m));
    if elsewhere {
        return None;
    }
    walls.get(i).map(|m| m.id.clone()).filter(|id| !id.is_empty())
}

impl App {
    /// Перечитать избранное и чёрный список (их могли поправить руками в проводнике или блокноте).
    pub(crate) fn refresh_lists(&mut self) {
        self.lists.fav_names = wallpaper::list_keys(&favorites_dir());
        match wallpaper::load_blacklist(&blacklist_path()) {
            Ok(b) => self.lists.banned = b,
            Err(e) => log(&format!("blacklist.txt не прочитался ({e}) — оставляю прежний список")),
        }
    }

    pub(crate) fn is_fav(&self, p: &std::path::Path) -> bool {
        self.lists.fav_names.contains(&wallpaper::key_of(p))
    }

    /// Сколько картинок в избранном.
    pub(crate) fn fav_count(&self) -> usize {
        self.lists.fav_names.len()
    }

    /// Сколько картинок в чёрном списке.
    pub(crate) fn ban_count(&self) -> usize {
        self.lists.banned.len()
    }

    /// Есть что вернуть из скрытых последним нажатием?
    pub(crate) fn can_undo_ban(&self) -> bool {
        !self.lists.last_banned.is_empty()
    }

    /// Все текущие обои в избранном?
    pub(crate) fn current_is_fav(&self) -> bool {
        !self.walls.current.is_empty() && self.walls.current.iter().all(|p| self.is_fav(p))
    }

    /// Убрать картинку из избранного. Если обои стоят прямо из папки избранного — файл
    /// переносим в кэш (а не удаляем), чтобы у Windows и у часов он остался на месте.
    pub(crate) fn drop_favorite(&mut self, cur: &std::path::Path) {
        let (moved, errors) = drop_favorite_in(&favorites_dir(), &self.files.cache, &mut self.walls.current, cur);
        for e in &errors {
            log(e);
        }
        if moved {
            self.save_state();
        }
    }

    /// Скопировать текущие обои в папку пользователя.
    pub(crate) fn save_current_to_folder(&self) {
        // раньше ошибки здесь молча пропадали: нажал «Сохранить», а файла нет — и непонятно почему
        for e in copy_into(&self.walls.current, &self.folder()) {
            log(&format!("сохранить в мою папку: {e}"));
        }
    }
}

/// В избранное / убрать из избранного — выбранные обои (все экраны или один монитор).
pub(crate) fn fav_toggle(a: &mut App, targets: Vec<PathBuf>) {
    let in_fav: Vec<bool> = targets.iter().map(|p| a.is_fav(p)).collect();
    match fav_action(&in_fav) {
        None => return,
        Some(FavAction::Remove) => {
            for p in &targets {
                a.drop_favorite(p);
            }
        }
        Some(FavAction::Add) => {
            let missing: Vec<PathBuf> = targets
                .iter()
                .zip(&in_fav)
                .filter(|(_, fav)| !**fav)
                .map(|(p, _)| p.clone())
                .collect();
            for e in copy_into(&missing, &favorites_dir()) {
                log(&format!("в избранное: {e}"));
            }
        }
    }
    a.refresh_lists();
    tell_ui(UiNews::Refresh);
}

/// «Больше не показывать» — выбранные обои; only — сменить обои только на этом мониторе.
pub(crate) fn ban_wallpapers(a: &mut App, targets: Vec<PathBuf>, only: Option<Vec<u16>>) {
    let keys: Vec<String> = targets.iter().map(|p| wallpaper::key_of(p)).filter(|k| !k.is_empty()).collect();
    if keys.is_empty() {
        return;
    }
    let list = match wallpaper::load_blacklist(&blacklist_path()) {
        Ok(l) => l,
        Err(e) => {
            log(&format!("blacklist.txt не прочитался ({e}) — не трогаю его"));
            return;
        }
    };
    let Some(list) = add_banned(list, &keys) else {
        return; // уже скрыты (например, нажали дважды, пока подбираются новые)
    };
    if let Err(e) = wallpaper::save_blacklist(&blacklist_path(), &list) {
        log(&format!("не удалось записать чёрный список: {e}"));
        return;
    }
    // скрытое не должно всплывать и из избранного (запоминаем, что убрали, — для «Вернуть»)
    a.lists.banned_favs.clear();
    for p in targets.clone() {
        if a.is_fav(&p) {
            a.drop_favorite(&p);
            // после переноса в кэш путь в current уже новый
            let key = wallpaper::key_of(&p);
            if let Some(now) = a.walls.current.iter().find(|c| wallpaper::key_of(c) == key) {
                a.lists.banned_favs.push(now.clone());
            }
        }
    }
    log(&format!("больше не показывать: {}", keys.join(", ")));
    a.lists.last_banned = keys;
    a.refresh_lists();
    if !a.shows_video() {
        a.start_change_on(only); // сразу другие обои — на этом мониторе или везде (поверх видео их не видно)
    }
    tell_ui(UiNews::Refresh);
}

/// «Больше не показывать» обои монитора i (пункт меню для одного экрана).
pub(crate) fn ban_on_monitor(a: &mut App, i: usize) {
    let t = a.targets_on(i);
    let key = t.first().map(|p| wallpaper::key_of(p)).unwrap_or_default();
    let only = ban_scope(a.mon_walls(), i, &key);
    ban_wallpapers(a, t, only);
}

/// «Вернуть последние скрытые»: убрать их из чёрного списка, а что было в избранном — вернуть туда.
pub(crate) fn unban_last(a: &mut App) {
    let mut list = match wallpaper::load_blacklist(&blacklist_path()) {
        Ok(l) => l,
        Err(e) => {
            log(&format!("blacklist.txt не прочитался ({e}) — не трогаю его"));
            return;
        }
    };
    list.retain(|k| !a.lists.last_banned.contains(k));
    if let Err(e) = wallpaper::save_blacklist(&blacklist_path(), &list) {
        log(&format!("не удалось записать чёрный список: {e}"));
        return;
    }
    a.lists.last_banned.clear();
    // что было в избранном — возвращаем туда (если файл ещё в кэше)
    let back: Vec<PathBuf> = std::mem::take(&mut a.lists.banned_favs)
        .into_iter()
        .filter(|p| p.is_file())
        .collect();
    if !back.is_empty() {
        for e in copy_into(&back, &favorites_dir()) {
            log(&format!("вернуть в избранное: {e}"));
        }
    }
    a.refresh_lists();
    tell_ui(UiNews::Refresh);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Foundation::RECT;

    /// Временная папка теста (с номером процесса), удаляется при выходе из теста.
    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("hora-fav-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            TempDir(p)
        }
        fn dir(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            std::fs::create_dir_all(&p).unwrap();
            p
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn file(dir: &Path, name: &str, text: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        p
    }

    fn wall(left: i32, file: Option<&str>, id: &str) -> MonWall {
        let rect = RECT {
            left,
            top: 0,
            right: left + 1920,
            bottom: 1080,
        };
        MonWall {
            rect,
            file: file.map(PathBuf::from),
            id: if id.is_empty() { Vec::new() } else { util::wide(id) },
        }
    }

    #[test]
    fn fav_button_adds_or_removes() {
        assert_eq!(fav_action(&[]), None, "ничего не выбрано — делать нечего");
        assert_eq!(fav_action(&[false]), Some(FavAction::Add));
        assert_eq!(fav_action(&[true]), Some(FavAction::Remove));
        // на двух экранах: одна уже в избранном, другая нет — добавляем недостающую, а не убираем первую
        assert_eq!(fav_action(&[true, false]), Some(FavAction::Add));
        assert_eq!(fav_action(&[true, true]), Some(FavAction::Remove));
    }

    #[test]
    fn copy_into_creates_folder_and_copies() {
        let t = TempDir::new("copy");
        let src = t.dir("cache");
        let a = file(&src, "a.jpg", "картинка a");
        let b = file(&src, "b.png", "картинка b");
        let dst = t.0.join("мои обои").join("вложенная");
        assert_eq!(copy_into(&[a, b], &dst), Vec::<String>::new());
        assert_eq!(std::fs::read_to_string(dst.join("a.jpg")).unwrap(), "картинка a");
        assert_eq!(std::fs::read_to_string(dst.join("b.png")).unwrap(), "картинка b");
    }

    // Ошибки копирования раньше молча глотались — теперь они возвращаются (и идут в журнал).
    #[test]
    fn copy_into_reports_errors_and_goes_on() {
        let t = TempDir::new("copy-err");
        let src = t.dir("cache");
        let missing = src.join("пропал.jpg");
        let ok = file(&src, "ok.jpg", "x");
        let dst = t.0.join("folder");
        let errors = copy_into(&[missing, ok], &dst);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("пропал.jpg"), "в ошибке должно быть имя файла: {}", errors[0]);
        assert!(dst.join("ok.jpg").exists(), "после ошибки остальные файлы всё равно копируются");
        // папку создать нельзя (на её месте файл) — одна внятная ошибка, а не тишина
        let blocker = file(&t.0, "занято", "это файл, а не папка");
        let errors = copy_into(&[src.join("ok.jpg")], &blocker);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("не удалось создать папку"));
    }

    #[test]
    fn copy_into_same_folder_leaves_file_alone() {
        let t = TempDir::new("copy-same");
        let dir = t.dir("folder");
        let a = file(&dir, "a.jpg", "как было");
        // обои и так стоят из этой папки — копировать файл в самого себя нельзя (он бы обнулился);
        // путь мог прийти в другом регистре — это тот же файл
        let shouting = PathBuf::from(a.to_string_lossy().to_uppercase());
        assert_eq!(copy_into(&[a.clone(), shouting], &dir), Vec::<String>::new());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "как было");
    }

    #[test]
    fn dropping_favorite_that_is_on_desktop_moves_it_to_cache() {
        let t = TempDir::new("drop-move");
        let (fav, cache) = (t.dir("favorites"), t.dir("cache"));
        let on_desk = file(&fav, "wallhaven-ab12cd.jpg", "стоит на столе");
        let other = file(&cache, "other.jpg", "x");
        let mut current = vec![on_desk.clone(), other.clone()];
        let (moved, errors) = drop_favorite_in(&fav, &cache, &mut current, &on_desk);
        assert!(moved && errors.is_empty(), "{errors:?}");
        // файл не удалён, а переехал в кэш, и программа знает его новое место
        let now = cache.join("wallhaven-ab12cd.jpg");
        assert!(!on_desk.exists());
        assert_eq!(std::fs::read_to_string(&now).unwrap(), "стоит на столе");
        assert_eq!(current, [now, other]);
    }

    // Windows называет файл в другом регистре, чем чтение папки. Со строгим сравнением путей
    // стоящая на столе картинка удалялась, а не переносилась — обои пропадали.
    #[test]
    fn dropping_favorite_ignores_path_case() {
        let t = TempDir::new("drop-case");
        let (fav, cache) = (t.dir("favorites"), t.dir("cache"));
        let real = file(&fav, "wallhaven-ab12cd.jpg", "стоит на столе");
        let as_windows_says = PathBuf::from(real.to_string_lossy().to_uppercase());
        let mut current = vec![as_windows_says.clone()];
        let (moved, errors) = drop_favorite_in(&fav, &cache, &mut current, &as_windows_says);
        assert!(moved && errors.is_empty(), "{errors:?}");
        assert!(
            cache.join("wallhaven-ab12cd.jpg").exists(),
            "файл должен переехать в кэш, а не исчезнуть"
        );
        assert_eq!(current, [cache.join("wallhaven-ab12cd.jpg")]);
    }

    #[test]
    fn dropping_favorite_copy_just_deletes_it() {
        let t = TempDir::new("drop-copy");
        let (fav, cache) = (t.dir("favorites"), t.dir("cache"));
        // на столе стоит файл из кэша, в избранном — его копия (и ещё одна, с другим расширением)
        let on_desk = file(&cache, "pic.jpg", "x");
        file(&fav, "pic.jpg", "копия");
        file(&fav, "pic.png", "ещё копия");
        let keep = file(&fav, "keep.jpg", "другая картинка");
        let mut current = vec![on_desk.clone()];
        let (moved, errors) = drop_favorite_in(&fav, &cache, &mut current, &on_desk);
        assert!(!moved && errors.is_empty(), "{errors:?}");
        assert!(!fav.join("pic.jpg").exists() && !fav.join("pic.png").exists());
        assert!(keep.exists(), "чужую картинку из избранного убирать нельзя");
        assert!(on_desk.exists());
        assert_eq!(current, [on_desk]);
        // картинки в избранном нет — ничего не происходит
        assert_eq!(
            drop_favorite_in(&fav, &cache, &mut current, Path::new("C:\\нет\\такой.jpg")),
            (false, vec![])
        );
    }

    #[test]
    fn ban_list_grows_without_duplicates() {
        let list = vec!["a".to_string(), "b".to_string()];
        assert_eq!(
            add_banned(list.clone(), &["c".into(), "a".into()]),
            Some(vec!["a".to_string(), "b".into(), "c".into()])
        );
        // одна и та же картинка на двух экранах — в списке она один раз
        assert_eq!(add_banned(vec![], &["x".into(), "x".into()]), Some(vec!["x".to_string()]));
        // всё уже скрыто (нажали дважды) — файл не переписываем и обои второй раз не меняем
        assert_eq!(add_banned(list, &["b".into(), "a".into()]), None);
    }

    #[test]
    fn ban_on_one_monitor_changes_only_it() {
        let walls = [wall(0, Some("C:\\c\\one.jpg"), "A"), wall(1920, Some("C:\\c\\two.jpg"), "B")];
        assert_eq!(ban_scope(&walls, 0, "one"), Some(util::wide("A")));
        assert_eq!(ban_scope(&walls, 1, "two"), Some(util::wide("B")));
    }

    #[test]
    fn ban_changes_all_monitors_when_picture_is_elsewhere_too() {
        // та же картинка (пусть и копия из другой папки) стоит и на втором мониторе — меняем все
        let walls = [wall(0, Some("C:\\cache\\pic.jpg"), "A"), wall(1920, Some("D:\\fav\\PIC.png"), "B")];
        assert_eq!(ban_scope(&walls, 0, "pic"), None);
        // идентификатор монитора неизвестен или монитора с таким номером нет — тоже все
        let unknown = [wall(0, Some("C:\\c\\one.jpg"), ""), wall(1920, None, "B")];
        assert_eq!(ban_scope(&unknown, 0, "one"), None);
        assert_eq!(ban_scope(&unknown, 5, "one"), None);
        assert_eq!(ban_scope(&[], 0, ""), None);
    }
}
