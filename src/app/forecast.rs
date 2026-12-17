// Погода: загрузка в фоне и обновление по таймеру.
use super::{spawn_worker, App};
use crate::msg::{kill_timer, post_parcel, set_timer, T_TRIM, T_WEATHER, WM_WEATHER_DONE};
use crate::util::log;
use crate::weather;

/// Что фоновый поток присылает окну: для каких координат грузили и что получилось.
pub(crate) struct WeatherParcel {
    pub(crate) lat: f64,
    pub(crate) lon: f64,
    pub(crate) result: Result<weather::Weather, String>,
}

/// Погода: что загружено и идёт ли загрузка.
#[derive(Default)]
pub(super) struct Forecast {
    /// Последняя загруженная погода (None — ещё не грузили или город сменили).
    now: Option<weather::Weather>,
    /// Загрузка идёт.
    busy: bool,
    /// Последняя ошибка загрузки (пусто — её не было).
    status: String,
}

impl Forecast {
    /// Последняя загруженная погода. Метод самой части, а не App: часам нужна и погода, и свои
    /// окна одновременно, а заём всего состояния ради одного поля этому мешал бы.
    pub(super) fn now(&self) -> Option<&weather::Weather> {
        self.now.as_ref()
    }
}

/// Через сколько миллисекунд грузить погоду снова: после удачи — через полчаса, после ошибки — через 10 минут.
fn next_weather_ms(loaded: bool) -> u32 {
    if loaded {
        30 * 60 * 1000
    } else {
        10 * 60 * 1000
    }
}

impl App {
    /// Погода включена и город выбран?
    pub(crate) fn weather_ready(&self) -> bool {
        self.cfg.weather && !self.cfg.weather_city.is_empty()
    }

    /// Последняя загруженная погода.
    pub(crate) fn weather(&self) -> Option<&weather::Weather> {
        self.weather.now()
    }

    /// Последняя ошибка загрузки погоды (пусто — её не было).
    pub(crate) fn weather_status(&self) -> &str {
        &self.weather.status
    }

    /// Погода сейчас загружается?
    pub(crate) fn weather_busy(&self) -> bool {
        self.weather.busy
    }

    /// Город сменили — прежнюю погоду больше не показываем.
    pub(super) fn forget_weather(&mut self) {
        self.weather.now = None;
    }

    /// Загрузить погоду в фоне; ответ придёт сообщением WM_WEATHER_DONE.
    pub(crate) fn start_weather(&mut self) {
        kill_timer(self.hwnd, T_WEATHER);
        if !self.weather_ready() || self.weather.busy {
            return;
        }
        self.weather.busy = true;
        let (lat, lon) = (self.cfg.weather_lat, self.cfg.weather_lon);
        let hwnd = self.hwnd as usize;
        let spawned = spawn_worker(move || {
            let done = WeatherParcel {
                lat,
                lon,
                result: weather::fetch(lat, lon),
            };
            post_parcel(hwnd, WM_WEATHER_DONE, 0, done);
        });
        if !spawned {
            self.weather.busy = false;
            log("не удалось запустить поток загрузки погоды — попробую через 10 минут");
            // иначе погода не обновилась бы до перезапуска: таймер заводит только пришедший ответ
            set_timer(self.hwnd, T_WEATHER, next_weather_ms(false));
        }
    }

    pub(crate) fn weather_done(&mut self, lat: f64, lon: f64, r: Result<weather::Weather, String>) {
        self.weather.busy = false;
        // пока грузили, город сменили — этот ответ уже не нужен, грузим заново
        if lat != self.cfg.weather_lat || lon != self.cfg.weather_lon {
            self.start_weather();
            return;
        }
        let next_ms = next_weather_ms(r.is_ok());
        match r {
            Ok(w) => {
                self.weather.now = Some(w);
                self.weather.status.clear();
            }
            Err(e) => {
                log(&format!("погода не загрузилась: {e}"));
                self.weather.status = e;
            }
        }
        if self.weather_ready() {
            set_timer(self.hwnd, T_WEATHER, next_ms);
        }
        self.tick_clock();
        set_timer(self.hwnd, T_TRIM, 2000);
    }
}

#[cfg(test)]
mod tests {
    use super::next_weather_ms;

    #[test]
    fn weather_is_reloaded_sooner_after_error() {
        assert_eq!(next_weather_ms(true), 1_800_000);
        assert_eq!(next_weather_ms(false), 600_000);
    }
}
