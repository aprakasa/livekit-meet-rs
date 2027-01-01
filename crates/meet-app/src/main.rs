// Release builds are plain GUI programs, without a console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
#[cfg(target_os = "macos")]
mod app_menu;
mod appearance;
mod background;
mod cameras;
mod home;
mod meet_app;
mod pre_join;
mod preview;
mod room;
mod server;
mod storage;
#[cfg(windows)]
mod title_bar;

use anyhow::Result;
use gpui::{
    App, AppContext, Bounds, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use gpui_component::Root;

use crate::meet_app::MeetApp;

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,wgpu=warn"))
        .init();
    // LiveKit needs tokio, which GPUI's own executor does not provide.
    let runtime = tokio::runtime::Runtime::new()?;
    let services = api::Services::new(runtime.handle().clone());

    gpui_platform::application()
        .with_assets(gpui_kit_assets::AllAssets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            room::bind_keys(cx);
            #[cfg(target_os = "macos")]
            app_menu::init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1200.), px(780.)),
                    cx,
                ))),
                window_min_size: Some(size(px(480.), px(420.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("LiveKit Meet".into()),
                    ..Default::default()
                }),
                // Linux finds the icon through the .desktop file of this name.
                app_id: Some("livekit-meet".to_owned()),
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                appearance::init(window, cx);
                let app = cx.new(|cx| MeetApp::new(services, window, cx));
                cx.new(|cx| Root::new(app, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
