//! Rado's list on a PocketBook: the InkView and Slint shell around ink-core's model. With the `preview` feature it
//! runs as a desktop window instead (`just preview`).

mod net;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use ink_core::api::{Action, Tier as CoreTier};
use ink_core::config;
use ink_core::model::{Heat as CoreHeat, Model, Screen, View};
use ink_core::refresh::Refresh;
use net::{Command, Outcome};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

/// How often the UI takes the network thread's news.
const TICK: Duration = Duration::from_secs(1);

fn now() -> chrono::DateTime<chrono::FixedOffset> {
    chrono::Local::now().fixed_offset()
}

/// `full_refresh` flashes the whole screen with what was last drawn.
fn run(config_path: &str, full_refresh: Rc<dyn Fn()>) -> Result<(), slint::PlatformError> {
    let config = config::load(config_path, std::fs::read_to_string(config_path));
    let ui = AppWindow::new()?;
    ui.set_config_path(config_path.into());
    let (tx, rx) = mpsc::channel();
    let (commands, commands_rx) = mpsc::channel();
    if let Ok(config) = &config {
        net::spawn(config.clone(), tx, commands_rx);
    }
    let model = Rc::new(RefCell::new(Model::new(config)));
    let shown: Rc<RefCell<Option<View>>> = Rc::default();

    let refresh = RefCell::new(Refresh::default());
    let render = Rc::new({
        let (ui, model, shown) = (ui.as_weak(), model.clone(), shown.clone());
        move || {
            let view = model.borrow().view(now());
            if shown.borrow().as_ref() == Some(&view) {
                return;
            }
            if let Some(ui) = ui.upgrade() {
                draw(&ui, &view);
                if refresh.borrow_mut().full(&view) {
                    // Slint draws the new page, as a partial update, before the event loop runs this timer.
                    let full_refresh = full_refresh.clone();
                    slint::Timer::single_shot(Duration::ZERO, move || full_refresh());
                }
            }
            shown.replace(Some(view));
        }
    });

    ui.on_acknowledge({
        let (model, render) = (model.clone(), render.clone());
        move || {
            model.borrow_mut().acknowledge(now());
            render();
        }
    });
    ui.on_turn_page({
        let (model, render) = (model.clone(), render.clone());
        move |forward| {
            model.borrow_mut().turn_page(forward);
            render();
        }
    });
    ui.on_tap({
        let (model, render) = (model.clone(), render.clone());
        move |index| {
            model.borrow_mut().tap(index as usize);
            render();
        }
    });
    ui.on_close_sheet({
        let (model, render) = (model.clone(), render.clone());
        move || {
            model.borrow_mut().close_sheet();
            render();
        }
    });
    let choose = Rc::new({
        let (model, render, commands) = (model.clone(), render.clone(), commands.clone());
        move |action| {
            if let Some((action, key)) = model.borrow_mut().choose(action) {
                let _ = commands.send(Command::Act(action, key));
            }
            render();
        }
    });
    ui.on_act({
        let (shown, choose) = (shown.clone(), choose.clone());
        move |index| {
            // The sheet's buttons are the ones last drawn.
            let action = match shown.borrow().as_ref() {
                Some(View::List(list)) => list.sheet.as_ref().and_then(|s| s.actions.get(index as usize)).map(|&(action, _)| action),
                _ => None,
            };
            if let Some(action) = action {
                choose(action);
            }
        }
    });
    ui.on_refresh(move || choose(Action::Refresh));
    ui.on_switch_screen({
        let (model, render, commands) = (model.clone(), render.clone(), commands.clone());
        move || {
            let screen = model.borrow_mut().switch_screen();
            let _ = commands.send(Command::Tefter(screen == Screen::Tefter));
            render();
        }
    });
    ui.on_tap_todo({
        let (model, render, commands) = (model.clone(), render.clone(), commands.clone());
        move |id| {
            if let Some((action, key)) = model.borrow_mut().tick(&id) {
                let _ = commands.send(Command::Act(action, key));
            }
            render();
        }
    });
    ui.on_exit(|| {
        let _ = slint::quit_event_loop();
    });

    #[cfg(feature = "panic-test")]
    slint::Timer::single_shot(Duration::from_secs(60), || panic!("panic-test: the forced panic of ink/README.md's device checklist"));
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, TICK, {
        let (model, render) = (model.clone(), render.clone());
        move || {
            for outcome in rx.try_iter() {
                let mut model = model.borrow_mut();
                match outcome {
                    Outcome::Listed(Ok(fetched)) => model.fetched(fetched, now()),
                    Outcome::Listed(Err(failure)) => model.failed(failure),
                    Outcome::Acted(result) => {
                        if model.acted(result, now()) {
                            let _ = commands.send(Command::Reload);
                        }
                    }
                }
            }
            render();
        }
    });
    // From inside the event loop, so the first page's full refresh comes after the page is drawn.
    slint::Timer::single_shot(Duration::ZERO, move || render());
    ui.run()
}

fn tier(tier: CoreTier) -> Tier {
    match tier {
        CoreTier::Low => Tier::Low,
        CoreTier::Normal => Tier::Normal,
        CoreTier::Urgent => Tier::Urgent,
    }
}

fn draw(ui: &AppWindow, view: &View) {
    match view {
        View::Setup { problem } => {
            ui.set_mode(Mode::Setup);
            ui.set_message(problem.into());
        }
        View::Waiting { text } => {
            ui.set_mode(Mode::Waiting);
            ui.set_message(text.into());
        }
        View::List(list) => {
            ui.set_mode(Mode::List);
            ui.set_workspace(list.workspace.as_str().into());
            ui.set_reviews(list.reviews as i32);
            ui.set_mine(list.mine as i32);
            ui.set_updated(list.updated.as_str().into());
            let banners: Vec<SharedString> = list.banners.iter().map(|b| b.into()).collect();
            ui.set_banners(ModelRc::new(VecModel::from(banners)));
            ui.set_mood(list.mood.into());
            ui.set_heat(match list.heat {
                CoreHeat::Clear => Heat::Clear,
                CoreHeat::Calm => Heat::Calm,
                CoreHeat::Warm => Heat::Warm,
                CoreHeat::Hot => Heat::Hot,
            });
            ui.set_urgent(list.urgent as i32);
            ui.set_new(list.new as i32);
            ui.set_tally(ModelRc::new(VecModel::from(list.tally.iter().map(|&t| tier(t)).collect::<Vec<_>>())));
            ui.set_tally_more(list.tally_more as i32);
            ui.set_hint(list.hint.into());
            let items: Vec<Item> = list
                .items
                .iter()
                .map(|i| Item {
                    title: i.title.as_str().into(),
                    age: i.age.as_str().into(),
                    tier: tier(i.tier),
                    new: i.new,
                    re_review: i.re_review,
                    yours: i.yours,
                    draft: i.draft,
                })
                .collect();
            ui.set_items(ModelRc::new(VecModel::from(items)));
            ui.set_page(list.page as i32);
            ui.set_pages(list.pages as i32);
            ui.set_sheet_open(list.sheet.is_some());
            if let Some(sheet) = &list.sheet {
                ui.set_sheet_title(sheet.title.as_str().into());
                let labels: Vec<SharedString> = sheet.actions.iter().map(|&(_, label)| label.into()).collect();
                ui.set_sheet_actions(ModelRc::new(VecModel::from(labels)));
            }
        }
        View::Tefter(tefter) => {
            ui.set_mode(Mode::Tefter);
            ui.set_sheet_open(false);
            ui.set_tefter_date(tefter.date.as_str().into());
            ui.set_progress(tefter.progress.as_str().into());
            let banners: Vec<SharedString> = tefter.banners.iter().map(|b| b.into()).collect();
            ui.set_banners(ModelRc::new(VecModel::from(banners)));
            let lines: Vec<Line> = tefter
                .lines
                .iter()
                .map(|l| Line { id: l.id.as_str().into(), text: l.text.as_str().into(), note: l.note.as_str().into(), done: l.done, from: l.from.as_str().into() })
                .collect();
            ui.set_lines(ModelRc::new(VecModel::from(lines)));
            ui.set_empty_text(tefter.empty.into());
            ui.set_page(tefter.page as i32);
            ui.set_pages(tefter.pages as i32);
        }
    }
}

/// The config file is the first argument, so the preview can point at its own.
#[cfg(not(feature = "device"))]
fn main() -> Result<(), slint::PlatformError> {
    let path = std::env::args().nth(1).unwrap_or_else(|| config::CONFIG_PATH.into());
    run(&path, Rc::new(|| {}))
}

#[cfg(feature = "device")]
fn main() {
    use inkview::Event;
    use inkview::bindings::{Inkview, NET_CONNECTED, PANEL_FLAGS_PANEL_NO_FB_OFFSET};
    use inkview::screen::{PixelFormat, Screen, WhichScreen};
    use inkview_slint::{Backend, Event as SlintEvent};

    fn run_on<P: PixelFormat + Copy + Default>(
        iv: &'static Inkview,
        screen: Screen<'static, P>,
        events: mpsc::Sender<SlintEvent>,
        ui_events: mpsc::Receiver<SlintEvent>,
    ) {
        slint::platform::set_platform(Box::new(Backend::new(screen, events, ui_events))).expect("the platform is set once");
        // SAFETY: FullUpdate takes no arguments; the backend's own screen updates run on this thread too.
        if let Err(e) = run(config::CONFIG_PATH, Rc::new(move || unsafe { iv.FullUpdate() })) {
            eprintln!("rado-ink: {e}");
        }
    }

    /// The sleep mode found at start, put back when the app ends.
    static SLEEP_MODE: std::sync::OnceLock<i32> = std::sync::OnceLock::new();

    /// Lets the device sleep and power off again on its own timers.
    fn let_sleep(iv: &Inkview) {
        if let Some(&mode) = SLEEP_MODE.get() {
            // SAFETY: both take plain values.
            unsafe {
                iv.iv_sleepmode(mode);
                iv.SetAutoPowerOff(true);
            }
        }
    }

    /// When the UI thread ends, by Exit or by a panic, lets the device sleep again and closes the app the InkView way,
    /// so the device never keeps a frozen page. When InkView closes the app itself, its Exit event does the first part.
    struct CloseOnDrop(&'static Inkview);
    impl Drop for CloseOnDrop {
        fn drop(&mut self) {
            let_sleep(self.0);
            // SAFETY: CloseApp takes no arguments; InkView returns to where the app was started from.
            unsafe { self.0.CloseApp() };
        }
    }

    let iv: &'static Inkview = Box::leak(Box::new(inkview::load()));
    let (events, ui_events) = mpsc::channel();
    std::thread::spawn({
        let events = events.clone();
        move || {
            let _close = CloseOnDrop(iv);
            // The framebuffer exists only once InkView has sent Init.
            while !matches!(ui_events.recv(), Ok(SlintEvent::InkviewEvent(Event::Init))) {}
            match WhichScreen::new(iv) {
                WhichScreen::BB8(screen) => run_on(iv, screen, events, ui_events),
                WhichScreen::RGB24(screen) => run_on(iv, screen, events, ui_events),
            }
        }
    });
    inkview::iv_main(iv, move |event| {
        if event == Event::Init {
            // SAFETY: InkView calls on the InkView thread, before the UI thread draws anything.
            unsafe {
                iv.SetPanelType(PANEL_FLAGS_PANEL_NO_FB_OFFSET as i32);
                // The device stays awake while the app shows; let_sleep puts its timers back.
                let _ = SLEEP_MODE.set(iv.GetSleepmode());
                iv.iv_sleepmode(0);
                iv.SetAutoPowerOff(false);
                // NetConnect shows its own dialog and hung once when called off this thread, so it runs here and
                // only while Wi-Fi is down.
                if iv.QueryNetwork() as u32 & NET_CONNECTED == 0 {
                    iv.NetConnect(std::ptr::null());
                }
            }
        }
        if event == Event::Exit {
            let_sleep(iv);
        }
        events.send(SlintEvent::InkviewEvent(event)).ok()
    });
}
