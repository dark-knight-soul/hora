// Живые обои: эффекты поверх картинки и видео вместо неё.
use super::App;
use crate::config::{LiveEffect, LiveMode, VideoSource, WallMode};
use crate::i18n::tr;
use crate::msg::{tell_ui, UiNews};
use crate::util::log;
use crate::{i18n, live, util};
use std::path::PathBuf;
use windows_sys::Win32::Foundation::HWND;

/// Живые обои: их процесс, найденные видео и то, что показывается на самом деле.
pub(super) struct LiveState {
    /// Связь с процессом живых обоев (эффекты и видео рисует отдельный процесс).
    host: live::Live,
    /// Найденные видео (своя папка и Wallpaper Engine).
    videos: Vec<live::VideoItem>,
    /// Когда последний раз искали видео.
    videos_at: Option<std::time::Instant>,
    /// Что живые обои показывают на самом деле (с учётом погоды и наличия видео).
    mode: live::Mode,
}

impl LiveState {
    /// `hwnd` — главное окно: ему процесс живых обоев шлёт новости.
    pub(super) fn new(hwnd: HWND) -> LiveState {
        LiveState {
            host: live::Live::new(hwnd as isize),
            videos: Vec::new(),
            videos_at: None,
            mode: live::Mode::Off,
        }
    }
}

/// Эффект «по погоде» по коду погоды (коды WMO, как их отдаёт сервис погоды): снегопад — снег,
/// дождь и гроза — дождь, ясная ночь — звёзды; в остальную погоду — ничего.
fn effect_for_weather(code: i32, is_day: bool) -> live::Effect {
    match code {
        71..=77 | 85 | 86 => live::Effect::Snow,
        51..=67 | 80..=82 | 95..=99 => live::Effect::Rain,
        0..=2 if !is_day => live::Effect::Stars,
        _ => live::Effect::None,
    }
}

impl App {
    /// Папка пользователя с его видео.
    pub(crate) fn video_folder(&self) -> PathBuf {
        if self.cfg.video_folder.trim().is_empty() {
            util::app_dir().join("videos")
        } else {
            PathBuf::from(self.cfg.video_folder.trim())
        }
    }

    /// Найденные видео (своя папка и Wallpaper Engine).
    pub(crate) fn videos(&self) -> &[live::VideoItem] {
        &self.live.videos
    }

    /// Что с процессом живых обоев: работает, ждёт запуска или запустить его не удалось.
    /// (Спрашиваем у Windows, жив ли процесс, — отсюда `&mut`.)
    pub(crate) fn live_health(&mut self) -> live::Health {
        self.live.host.health()
    }

    /// Вместо картинки сейчас показывается видео? Тогда обои и их фон не видны, и многое с ними делать незачем.
    pub(super) fn shows_video(&self) -> bool {
        matches!(self.live.mode, live::Mode::Video(_))
    }

    /// Процесс живых обоев прислал новости: разобрать их; если он закрылся — запустить заново
    /// (когда режим ещё включён).
    pub(crate) fn pump_live(&mut self) {
        if self.live.host.pump() {
            self.sync_live();
        }
    }

    /// Остановить живые обои: их процесс уберёт свои слои и закроется.
    pub(crate) fn stop_live(&mut self) {
        self.live.host.stop();
    }

    /// Перечитать список видео (своя папка и обои Wallpaper Engine).
    pub(crate) fn refresh_videos(&mut self, force: bool) {
        if !force
            && self
                .live
                .videos_at
                .map(|t| t.elapsed() < std::time::Duration::from_secs(30))
                .unwrap_or(false)
        {
            return;
        }
        let src = self.cfg.video_source;
        self.live.videos = live::scan(&self.video_folder(), src != VideoSource::We, src != VideoSource::Folder);
        self.live.videos_at = Some(std::time::Instant::now());
    }

    /// Выбрать видео номер `i` из найденных: оно становится текущим, живые обои переходят на видео.
    /// false — такого номера нет (список с тех пор изменился), ничего не сделано.
    pub(crate) fn pick_video(&mut self, i: usize) -> bool {
        let Some(v) = self.live.videos.get(i) else { return false };
        self.cfg.video = v.path.to_string_lossy().into_owned();
        self.cfg.live = LiveMode::Video;
        self.status.say(if i18n::en() {
            format!("video: {}", v.title)
        } else {
            format!("видео: {}", v.title)
        });
        true
    }

    /// Эффект с учётом «по погоде»: снегопад — снег, дождь и гроза — дождь, ясная ночь — звёзды.
    ///
    /// Здесь выбор из настроек (LiveEffect) превращается в то, что рисует процесс живых обоев (live::Effect).
    /// Это разные перечисления не случайно: в настройках есть «по погоде», а у процесса — «ничего»,
    /// и его номера эффектов уходят в сообщениях между процессами.
    pub(crate) fn live_effect(&self) -> live::Effect {
        match self.cfg.live_effect {
            LiveEffect::Snow => live::Effect::Snow,
            LiveEffect::Rain => live::Effect::Rain,
            LiveEffect::Stars => live::Effect::Stars,
            LiveEffect::Leaves => live::Effect::Leaves,
            LiveEffect::Fireflies => live::Effect::Fireflies,
            LiveEffect::Weather => match self.weather.now() {
                Some(w) => effect_for_weather(w.code, w.is_day),
                None => live::Effect::None,
            },
        }
    }

    /// Что живые обои будут показывать на самом деле: «по погоде» в ясный день — ничего (процесс не нужен),
    /// видео — только если файл есть (иначе обычные обои).
    fn resolve_live(&mut self) -> live::Mode {
        match self.cfg.live {
            LiveMode::Effects => match self.live_effect() {
                live::Effect::None => live::Mode::Off,
                e => live::Mode::Effects(e),
            },
            LiveMode::Video => {
                // видео ещё не выбрано или файл пропал — берём первое существующее из найденных
                if !PathBuf::from(self.cfg.video.trim()).is_file() {
                    self.refresh_videos(false);
                    if let Some(v) = self.live.videos.iter().find(|v| v.path.is_file()) {
                        let p = v.path.to_string_lossy().into_owned();
                        if p != self.cfg.video {
                            self.cfg.video = p;
                            self.save_cfg();
                        }
                    }
                }
                let p = PathBuf::from(self.cfg.video.trim());
                if p.is_file() {
                    live::Mode::Video(p)
                } else {
                    live::Mode::Off
                }
            }
            LiveMode::Off => live::Mode::Off,
        }
    }

    /// Заново решить, что живые обои показывают на самом деле (зовётся перед каждой перерисовкой часов).
    /// true — они включены.
    pub(super) fn refresh_live_mode(&mut self) -> bool {
        self.live.mode = self.resolve_live();
        self.live.mode != live::Mode::Off
    }

    /// Передать живым обоям настройки и окна мониторов (вызывается после каждой перерисовки часов).
    pub(crate) fn sync_live(&mut self) {
        let mode = self.live.mode.clone();
        let video = matches!(mode, live::Mode::Video(_));
        let faces = if mode == live::Mode::Off {
            Vec::new()
        } else {
            self.clock.live_faces(video)
        };
        let (density, span, pause_battery) = (self.cfg.live_density, self.cfg.wall_mode == WallMode::Span, self.cfg.live_battery);
        self.live.host.update(
            live::Settings {
                mode,
                density,
                span,
                pause_battery,
            },
            faces,
        );
    }

    /// Следующее видео (случайное из найденных, но не то же самое).
    pub(crate) fn next_video(&mut self) {
        self.refresh_videos(true);
        if self.live.videos.is_empty() {
            self.status
                .say(tr("нет видео: положите mp4 в папку videos или подпишитесь на видеообои в Wallpaper Engine").into());
            log(self.status.text());
            // следующий круг всё равно назначаем — вдруг видео появятся
            self.walls.last_change = util::now_unix();
            self.schedule_wallpaper();
            tell_ui(UiNews::Refresh);
            return;
        }
        let cur = PathBuf::from(self.cfg.video.trim());
        let others: Vec<usize> = (0..self.live.videos.len()).filter(|&i| self.live.videos[i].path != cur).collect();
        let i = if others.is_empty() {
            0
        } else {
            others[util::Rng::new().below(others.len())]
        };
        let v = self.live.videos[i].clone();
        self.cfg.video = v.path.to_string_lossy().into_owned();
        self.save_cfg();
        self.status.say(if i18n::en() {
            format!("video: {}", v.title)
        } else {
            format!("видео: {}", v.title)
        });
        self.walls.last_change = util::now_unix();
        self.save_state();
        self.schedule_wallpaper();
        self.tick_clock(); // режим, часы поверх видео и сами живые обои — заново
    }
}

#[cfg(test)]
mod tests {
    use super::effect_for_weather;
    use crate::live::Effect;

    // эффект «по погоде»: что рисуем при каком коде погоды
    #[test]
    fn weather_effect() {
        // снег и снежные ливни — снег, днём и ночью
        for code in [71, 73, 75, 77, 85, 86] {
            assert_eq!(effect_for_weather(code, true), Effect::Snow, "код {code}");
            assert_eq!(effect_for_weather(code, false), Effect::Snow, "код {code}");
        }
        // морось, дождь, ливни и гроза — дождь
        for code in [51, 55, 61, 65, 67, 80, 82, 95, 96, 99] {
            assert_eq!(effect_for_weather(code, true), Effect::Rain, "код {code}");
        }
        // ясно и малооблачно: ночью звёзды, днём ничего
        for code in [0, 1, 2] {
            assert_eq!(effect_for_weather(code, false), Effect::Stars, "код {code}");
            assert_eq!(effect_for_weather(code, true), Effect::None, "код {code}");
        }
        // пасмурно, туман и неизвестные коды — ничего
        for code in [3, 45, 48, 50, 68, 78, 83, 94, 100, -1] {
            assert_eq!(effect_for_weather(code, false), Effect::None, "код {code}");
        }
    }
}
