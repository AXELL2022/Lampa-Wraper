//! Оболочка Lampa для Linux: окно GTK4 и WebKitGTK 6.0. Плееры, TorrServer, настройки и
//! обновления живут в `lampa-core`, общем с оболочкой Windows.

mod bridge;
mod tray;
mod updater;
mod vblank;

use gtk4::prelude::*;
use gtk4::{gio, glib};
use lampa_core::commands::{self, Commands};
use lampa_core::player::Players;
use lampa_core::static_server;
use lampa_core::torrserver::{self, TorrServer};
use lampa_core::window_state::{self, WindowState};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use webkit6::prelude::*;
use webkit6::{NavigationPolicyDecision, NavigationType, PolicyDecisionType, WebView};

const APP_ID: &str = "com.lampa.desktop";
/// К этому адресу WebKit привязывает настройки и историю Lampa, менять его нельзя.
const PAGE_ORIGIN: &str = "http://127.0.0.1:38090";
/// Сюда пакет кладёт собранную Lampa (`web/`) и TorrServer.
const LIB_DIR: &str = "/usr/lib/lampa-gtk";

/// Папка или файл, который при разработке подменяет переменная окружения.
fn path(variable: &str, default: impl FnOnce() -> PathBuf) -> PathBuf {
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(default)
}

fn config_dir() -> PathBuf {
    path("LAMPA_CONFIG_DIR", || glib::user_config_dir().join(APP_ID))
}

fn main() -> glib::ExitCode {
    // Отрисовка GTK через Vulkan роняет частоту WebKit на видеокартах NVIDIA.
    // Переменная должна быть задана до запуска GTK.
    if std::env::var_os("GSK_RENDERER").is_none() {
        std::env::set_var("GSK_RENDERER", "gl");
    }
    let app = gtk4::Application::builder().application_id(APP_ID).build();
    let core = Rc::new(RefCell::new(None::<Arc<TorrServer>>));
    // Повторный запуск приходит сюда же, в уже работающую программу.
    app.connect_activate(glib::clone!(
        #[strong]
        core,
        move |app| {
            // Окно может быть спрятано в трей: показываем его, а не создаём второе.
            if let Some(window) = app.windows().into_iter().next() {
                window.present();
                return;
            }
            match static_server::start(
                path("LAMPA_WEB_DIR", || PathBuf::from(LIB_DIR).join("web")),
                static_server::PORT,
            ) {
                Ok(_) => *core.borrow_mut() = Some(build_window(app)),
                Err(err) => show_fatal(app, &err),
            }
        }
    ));
    let code = app.run();
    if let Some(torr) = core.take() {
        torr.stop();
    }
    code
}

/// Без своего адреса страница откроется пустой и без настроек, поэтому вместо окна — причина.
fn show_fatal(app: &gtk4::Application, text: &str) {
    eprintln!("{text}");
    let dialog = gtk4::AlertDialog::builder()
        .message("Не удалось открыть Lampa")
        .detail(text)
        .buttons(["Закрыть"])
        .build();
    let hold = app.hold();
    let app = app.clone();
    dialog.choose(gtk4::Window::NONE, gio::Cancellable::NONE, move |_| {
        drop(hold);
        app.quit();
    });
}

/// WebKit округляет частоту отрисовки страницы до ~60 кадров в секунду, если не выключить эту
/// настройку; настоящую частоту монитора даёт [`vblank`].
fn disable_60fps_preference(settings: &webkit6::Settings) {
    let Some(features) = webkit6::Settings::all_features() else {
        return;
    };
    for feature in (0..features.length()).filter_map(|index| features.get(index)) {
        if feature.identifier().as_deref() == Some("PreferPageRenderingUpdatesNear60FPS") {
            settings.set_feature_enabled(&feature, false);
        }
    }
}

fn create_webview() -> WebView {
    let data = path("LAMPA_PROFILE_DIR", || glib::user_data_dir().join(APP_ID));
    let cache = path("LAMPA_PROFILE_DIR", || glib::user_cache_dir().join(APP_ID));
    let network = webkit6::NetworkSession::new(data.to_str(), cache.to_str());
    // Без файла WebKit хранит куки только в памяти, и вход на сайты теряется при выходе.
    if let Some(cookies) = network.cookie_manager() {
        let _ = std::fs::create_dir_all(&data);
        cookies.set_persistent_storage(
            &data.join("cookies.sqlite").to_string_lossy(),
            webkit6::CookiePersistentStorage::Sqlite,
        );
    }
    let webview = WebView::builder()
        .network_session(&network)
        // Плеер Lampa запускает видео не сразу после нажатия.
        .website_policies(
            &webkit6::WebsitePolicies::builder()
                .autoplay(webkit6::AutoplayPolicy::Allow)
                .build(),
        )
        .build();
    if let Some(settings) = WebViewExt::settings(&webview) {
        disable_60fps_preference(&settings);
        settings.set_enable_developer_extras(cfg!(debug_assertions));
    }
    webview
}

fn build_window(app: &gtk4::Application) -> Arc<TorrServer> {
    let config = config_dir();
    let webview = create_webview();

    let (exit_tx, exit_rx) = async_channel::unbounded();
    let players = Players::new(Arc::new(move |id, code| {
        let _ = exit_tx.send_blocking((id, code));
    }));
    let torr = Arc::new(TorrServer::new(
        path("LAMPA_TORRSERVER", || {
            PathBuf::from(LIB_DIR).join("TorrServer")
        }),
        config.join("torrserver"),
        torrserver::PORT,
    ));
    let commands = Arc::new(Commands::new(players, torr.clone()));
    bridge::install(&webview, commands);
    glib::spawn_future_local(glib::clone!(
        #[weak]
        webview,
        async move {
            while let Ok((id, code)) = exit_rx.recv().await {
                bridge::process_exit(&webview, id, code);
            }
        }
    ));
    std::thread::spawn({
        let torr = torr.clone();
        move || {
            // Ошибку показывает индикатор TorrServer на странице.
            let _ = torr.start();
        }
    });

    let state = window_state::load(&config.join("window.json")).unwrap_or_else(|err| {
        eprintln!("Не удалось прочитать размер окна: {err}");
        WindowState::default()
    });
    let (width, height) = state.size().unwrap_or((1280, 800));
    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Lampa")
        .icon_name(APP_ID)
        .default_width(width)
        .default_height(height)
        .child(&webview)
        .build();
    window.set_size_request(window_state::MIN_WIDTH, window_state::MIN_HEIGHT);
    if state.maximized {
        window.maximize();
    }
    let header = gtk4::HeaderBar::new();
    window.set_titlebar(Some(&header));
    let save_size = track_size(&window, state, config.join("window.json"));
    setup_tray(app, &window, config.join("tray.json"), save_size);
    updater::remove_old_packages();
    if !cfg!(debug_assertions) {
        glib::timeout_add_local_once(
            Duration::from_secs(3),
            glib::clone!(
                #[weak]
                window,
                move || updater::check(&window, false)
            ),
        );
    }

    // Окно на весь экран разворачивает сам WebKit, от оболочки нужно убрать заголовок.
    webview.connect_enter_fullscreen(glib::clone!(
        #[weak]
        header,
        #[upgrade_or]
        false,
        move |_| {
            header.set_visible(false);
            false
        }
    ));
    webview.connect_leave_fullscreen(glib::clone!(
        #[weak]
        header,
        #[upgrade_or]
        false,
        move |_| {
            header.set_visible(true);
            false
        }
    ));
    keep_app_page(&webview);

    webview.load_uri(&format!("{PAGE_ORIGIN}/"));
    window.present();
    webview.grab_focus();
    torr
}

/// Пока значок в трее виден и настройка включена, крестик прячет окно; программу закрывает
/// «Выход» в меню значка.
fn setup_tray(
    app: &gtk4::Application,
    window: &gtk4::ApplicationWindow,
    file: PathBuf,
    save_size: Rc<dyn Fn()>,
) {
    let minimize = Rc::new(Cell::new(tray::load_preference(&file)));
    let online = Rc::new(Cell::new(false));
    let handle: Rc<RefCell<Option<tray::TrayHandle>>> = Rc::default();

    window.connect_close_request(glib::clone!(
        #[strong]
        minimize,
        #[strong]
        online,
        move |window| {
            if online.get() && minimize.get() {
                window.set_visible(false);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));

    tray::start(
        minimize.get(),
        glib::clone!(
            #[strong]
            handle,
            #[strong]
            online,
            move |result| match result {
                Ok(tray) => {
                    online.set(true);
                    *handle.borrow_mut() = Some(tray);
                }
                Err(err) => eprintln!("Значок в трее недоступен: {err}"),
            }
        ),
        glib::clone!(
            #[weak]
            app,
            #[weak]
            window,
            move |event| match event {
                tray::TrayEvent::Toggle if window.is_visible() => {
                    save_size();
                    window.set_visible(false);
                }
                tray::TrayEvent::Toggle | tray::TrayEvent::Show => window.present(),
                tray::TrayEvent::ToggleMinimize => {
                    let enabled = !minimize.get();
                    match lampa_core::tray_settings::save(&file, enabled) {
                        Ok(()) => minimize.set(enabled),
                        Err(err) => eprintln!("Не удалось сохранить настройку трея: {err}"),
                    }
                    let current = minimize.get();
                    if let Some(tray) = handle.borrow().as_ref() {
                        tray.update(|tray| tray.minimize_to_tray = current);
                    }
                }
                tray::TrayEvent::CheckUpdates => updater::check(&window, true),
                tray::TrayEvent::Quit => {
                    save_size();
                    app.quit();
                }
                tray::TrayEvent::Online(available) => {
                    online.set(available);
                    // Трей пропал: спрятанное окно иначе было бы не вернуть.
                    if !available && !window.is_visible() {
                        window.present();
                    }
                }
            }
        ),
    );
}

fn open_in_browser(url: &str) {
    if let Err(err) = commands::open_url(url) {
        eprintln!("Не удалось открыть ссылку: {err}");
    }
}

/// В окне живёт только Lampa. Ссылки на сайты открываются в браузере; встроенные страницы
/// (трейлеры YouTube) работают внутри.
fn keep_app_page(webview: &WebView) {
    webview.connect_decide_policy(|_, decision, kind| {
        let Some(action) = decision
            .downcast_ref::<NavigationPolicyDecision>()
            .and_then(|decision| decision.navigation_action())
        else {
            return false;
        };
        let Some(url) = action.request().and_then(|request| request.uri()) else {
            return false;
        };
        let new_window = kind == PolicyDecisionType::NewWindowAction;
        let link = action.navigation_type() == NavigationType::LinkClicked;
        if !new_window && (!link || bridge::is_app_url(&url)) {
            return false;
        }
        decision.ignore();
        if link || action.is_user_gesture() {
            open_in_browser(&url);
        }
        true
    });
    // Страница ушла на чужой адрес без нажатия на ссылку: возвращаем Lampa.
    webview.connect_load_changed(|view, event| {
        if event == webkit6::LoadEvent::Committed
            && !view.uri().is_some_and(|uri| bridge::is_app_url(&uri))
        {
            view.load_uri(&format!("{PAGE_ORIGIN}/"));
        }
    });
}

/// Запоминает размер окна через 600 мс после последнего изменения и при закрытии. Место окна
/// Wayland программам не сообщает. Возвращает функцию, которая сохраняет размер сразу.
fn track_size(window: &gtk4::ApplicationWindow, state: WindowState, file: PathBuf) -> Rc<dyn Fn()> {
    let state = Rc::new(RefCell::new(state));
    let generation = Rc::new(Cell::new(0_u64));
    let save: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        state,
        move || {
            if let Err(err) = window_state::save_atomic(&file, &state.borrow()) {
                eprintln!("Не удалось сохранить размер окна: {err}");
            }
        }
    ));
    let observe = glib::clone!(
        #[strong]
        save,
        move |window: &gtk4::ApplicationWindow| {
            if window.is_fullscreen() {
                return;
            }
            let mut state = state.borrow_mut();
            state.maximized = window.is_maximized();
            if !state.maximized {
                let (width, height) = window.default_size();
                state.width = Some(width);
                state.height = Some(height);
            }
            generation.set(generation.get() + 1);
            let expected = generation.get();
            glib::timeout_add_local_once(
                Duration::from_millis(600),
                glib::clone!(
                    #[strong]
                    generation,
                    #[strong]
                    save,
                    move || {
                        if generation.get() == expected {
                            save();
                        }
                    }
                ),
            );
        }
    );
    window.connect_default_width_notify(observe.clone());
    window.connect_default_height_notify(observe.clone());
    window.connect_maximized_notify(observe);
    window.connect_close_request(glib::clone!(
        #[strong]
        save,
        move |_| {
            save();
            glib::Propagation::Proceed
        }
    ));
    save
}
