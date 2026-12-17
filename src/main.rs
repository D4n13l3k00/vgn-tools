#![cfg_attr(windows, windows_subsystem = "windows")]

#[macro_use]
mod i18n;

mod core;
mod desktop;
mod storage;
mod ui;

use crate::{
    core::device,
    desktop::{instance, tray, update},
};
use gpui::{
    App, Bounds, Entity, QuitMode, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px,
    size,
};
use ui::Hub;

static ICON: std::sync::LazyLock<image::RgbaImage> = std::sync::LazyLock::new(|| {
    image::load_from_memory(include_bytes!("../assets/vgn.png"))
        .expect("VGN icon")
        .into_rgba8()
});

thread_local! {
    static OPENING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn show(cx: &mut App, hub: Entity<Hub>) {
    if let Some(window) = cx.windows().first() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        cx.activate(true);
        return;
    }
    if OPENING.replace(true) {
        return;
    }
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1160.), px(800.)),
            cx,
        ))),
        window_min_size: Some(size(px(910.), px(695.))),
        titlebar: Some(TitlebarOptions {
            title: Some("VGN Tools".into()),
            ..Default::default()
        }),
        app_id: Some("vgn-tools".into()),
        ..Default::default()
    };
    let task = cx.open_window(options, move |window, cx| {
        hub.read(cx).focus.clone().focus(window, cx);
        window.on_next_frame(|_, _| update::window_ready());
        if !hub.read(cx).has_tray() {
            let hub = hub.clone();
            window.on_window_should_close(cx, move |_, cx| {
                hub.update(cx, |hub, cx| hub.request_quit(cx));
                false
            });
        }
        OPENING.set(false);
        hub
    });
    cx.spawn(async move |cx| {
        if let Err(e) = task.await {
            eprintln!("{}: {e:#}", t!("Окно VGN Tools", "VGN Tools window"));
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
    cx.activate(true);
}

fn main() -> anyhow::Result<()> {
    if update::before_start()? {
        return Ok(());
    }
    if std::env::args().any(|arg| arg == "--inspect") {
        for d in device::enumerate()? {
            println!("{:04x}:{:04x} {}", d.vid, d.pid, d.product.name);
            println!("{:#?}", d.open()?.read()?);
        }
        return Ok(());
    }
    let (tx, rx) = async_channel::unbounded();
    if !instance::claim(tx.clone())? {
        return Ok(());
    }
    let start_hidden = std::env::args_os().any(|arg| arg == "--tray");
    gpui_platform::application()
        .with_assets(ui::icons::Icons)
        .run(move |cx| {
            let hub = cx.new(|cx| Hub::new(tx, cx));
            if hub.read(cx).has_tray() {
                cx.set_quit_mode(QuitMode::Explicit);
            }
            if !start_hidden || !hub.read(cx).has_tray() {
                show(cx, hub.clone());
            }
            cx.on_window_closed({
                let hub = hub.clone();
                move |cx, _| hub.update(cx, |hub, cx| hub.window_closed(cx))
            })
            .detach();
            cx.spawn(async move |cx| {
                while let Ok(event) = rx.recv().await {
                    cx.update(|cx| match event {
                        tray::Event::Quit => {
                            hub.update(cx, |hub, cx| hub.request_quit(cx));
                            show(cx, hub.clone());
                        }
                        tray::Event::Show => show(cx, hub.clone()),
                        tray::Event::Refresh => {
                            hub.update(cx, |hub, cx| hub.scan(cx));
                            show(cx, hub.clone());
                        }
                    });
                }
            })
            .detach();
        });
    Ok(())
}
