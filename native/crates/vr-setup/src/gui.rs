//! PGM Setup's window (egui on OpenGL). It only shows and asks: every step is pgm_dist_internal::setup, run by a worker
//! thread that the buttons send commands to; the window reads the shared model each frame.
use eframe::egui;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use pgm_dist_internal::setup::flow::{self, Choices, Event};
use pgm_dist_internal::setup::hub::{self, Hub, Offer, Token};
use pgm_dist_internal::setup::record::Record;
use pgm_dist_internal::setup::sys::Real;
use pgm_dist_internal::setup::trailer::Stamp;
use pgm_dist_internal::setup::{Env, Os, Product};

use crate::Args;

/// A window can be opened here (Windows always; Linux with an X11 or Wayland display).
pub fn display_available() -> bool {
    if cfg!(windows) { return true; }
    ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|k| std::env::var_os(k).map(|v| !v.is_empty()).unwrap_or(false))
}

#[derive(Default, Clone)]
struct Row { installed: Option<String>, removable: bool, offer: Option<Offer>, code: Option<String>, note: String, use_apt: bool, apt_possible: bool }

#[derive(Default)]
struct Model {
    hub: Option<String>,
    hub_input: String,
    user: Option<String>,
    /// a device sign-in waiting for the person: (code to approve, page)
    signing: Option<(String, String)>,
    rows: [Row; 4],
    focus: Option<Product>,
    busy: Option<String>,
    log: Vec<String>,
    progress: Option<(String, u64, u64)>,
    error: Option<String>,
    uninstall_only: Option<Product>,
    finished: Option<String>,
}
fn idx(p: Product) -> usize { Product::ALL.iter().position(|x| *x == p).unwrap_or(0) }

enum Cmd { SignIn(String), Install(Product, bool), Uninstall(Product), Quit }

type Shared = Arc<Mutex<Model>>;
fn lock(m: &Shared) -> std::sync::MutexGuard<'_, Model> { m.lock().unwrap_or_else(|e| e.into_inner()) }

pub fn run(args: Args, stamp: Option<Stamp>) -> Result<i32, String> {
    let model: Shared = Arc::default();
    {
        let mut m = lock(&model);
        m.hub_input = args.hub.clone().or_else(|| stamp.as_ref().map(|s| s.hub.clone())).unwrap_or_default();
        m.focus = args.uninstall.or(args.product).or_else(|| stamp.as_ref().and_then(|s| Product::from_id(&s.product)));
        m.uninstall_only = args.uninstall;
    }
    let (tx, rx) = mpsc::channel::<Cmd>();
    let cancel = Arc::new(AtomicBool::new(false));
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let started: Arc<Mutex<Option<std::thread::JoinHandle<()>>>> = Arc::default();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_title("PGM Setup").with_inner_size([620.0, 640.0]).with_min_inner_size([460.0, 420.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    // a window that cannot open (no libxkbcommon-x11, no OpenGL) may panic inside winit / glutin: its message becomes the
    // reason shown before going on in the terminal, instead of a panic printed at the person
    let why: Arc<Mutex<String>> = Arc::default();
    let (why2, s3) = (why.clone(), started.clone());
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if s3.lock().map(|s| s.is_none()).unwrap_or(true) { *why2.lock().unwrap_or_else(|e| e.into_inner()) = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_default(); }
        else { eprintln!("PGM Setup: {info}"); }
    }));
    let (m2, c2, s2, a2) = (model.clone(), cancel.clone(), started.clone(), args.clone());
    let tx_app = tx.clone();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| eframe::run_native("PGM Setup", opts, Box::new(move |cc| {
        // the worker starts with the window (it needs the window's context to ask for repaints)
        let ctx = cc.egui_ctx.clone();
        let h = std::thread::spawn(move || { worker(m2, ctx, rx, stamp, a2, c2); let _ = done_tx.send(()); });
        *s2.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
        Ok(Box::new(App { model: model.clone(), tx: tx_app, frames: 0, smoke: std::env::var("PGM_SETUP_SMOKE").ok().filter(|v| !v.is_empty()) }))
    }))));
    let _ = std::panic::take_hook();
    std::panic::set_hook(prev);
    let opened = started.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    cancel.store(true, Ordering::SeqCst);
    let _ = tx.send(Cmd::Quit);
    if opened { let _ = done_rx.recv_timeout(Duration::from_secs(5)); }
    match result {
        Ok(Ok(())) => Ok(0),
        Ok(Err(e)) if !opened => Err(e.to_string()),
        Ok(Err(e)) => { eprintln!("PGM Setup: {e}"); Ok(1) }
        Err(_) if !opened => { let w = why.lock().unwrap_or_else(|e| e.into_inner()).clone(); Err(if w.is_empty() { "the window failed to start".into() } else { w }) }
        Err(_) => Ok(1),
    }
}

fn refresh(env: &Env, m: &mut Model) {
    for p in Product::ALL { let r = &mut m.rows[idx(p)]; r.installed = flow::installed(env, p); r.removable = Record::load(env, p).is_some(); }
}

fn worker(model: Shared, ctx: egui::Context, rx: mpsc::Receiver<Cmd>, stamp: Option<Stamp>, args: Args, cancel: Arc<AtomicBool>) {
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
    let env = Env::current();
    let sys = Real::new(true);
    let os = Os::current();
    let repaint = || ctx.request_repaint();
    let say = |s: String| { lock(&model).log.push(s); repaint(); };
    let report = |e: Event| { match e { Event::Say(s) => lock(&model).log.push(s), Event::Progress { name, got, total } => lock(&model).progress = Some((name, got, total)) } repaint(); };
    refresh(&env, &mut lock(&model));
    let mut hub: Option<Hub> = None;
    let mut token: Option<Token> = None;
    // what a code installs, noted on its row
    let offer_for = |h: &Hub, p: Product, code: String| {
        let r = rt.block_on(h.offer(&code, os));
        let mut m = lock(&model);
        let row = &mut m.rows[idx(p)];
        match r {
            Ok(o) => { row.apt_possible = flow::apt_possible(&env, &sys, &o); row.offer = Some(o); row.code = Some(code); row.note.clear(); }
            Err(e) => { row.offer = None; row.code = None; row.note = if matches!(e.code(), 404 | 410) { format!("{} (signing in, above, gets a new one).", e.to_string().trim_end_matches('.')) } else { e.to_string() }; }
        }
        drop(m); repaint();
    };
    // a stamped download: its hub and its product's offer right away
    if let (Some(s), None) = (&stamp, args.uninstall) {
        if args.hub.as_deref().map(|h| h.trim_end_matches('/') == s.hub.trim_end_matches('/')).unwrap_or(true) {
            if let (Ok(h), Some(p)) = (Hub::new(&s.hub), Product::from_id(&s.product)) {
                lock(&model).hub = Some(h.base.clone());
                lock(&model).busy = Some(format!("Asking {} about {} ...", h.base, p.label()));
                repaint();
                offer_for(&h, p, s.code.clone());
                lock(&model).busy = None;
                hub = Some(h);
            }
        }
    }
    repaint();
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Quit => break,
            Cmd::SignIn(addr) => {
                let addr = if addr.contains("://") { addr.trim().to_string() } else { format!("https://{}", addr.trim()) };
                let h = match Hub::new(&addr) { Ok(h) => h, Err(e) => { lock(&model).error = Some(e.to_string()); repaint(); continue; } };
                { let mut m = lock(&model); m.busy = Some("Waiting for you to approve the sign-in on the page ...".into()); m.error = None; }
                repaint();
                let r = rt.block_on(hub::sign_in(&h, &crate::device_name(), &|s| {
                    let url = if s.verification_url.is_empty() { format!("{}/?device={}", h.base, s.user_code) } else { s.verification_url.clone() };
                    lock(&model).signing = Some((s.user_code.clone(), url.clone()));
                    crate::open_url(&url);
                    repaint();
                }, &|| cancel.load(Ordering::SeqCst)));
                { let mut m = lock(&model); m.signing = None; m.busy = None; }
                match r {
                    Ok(t) => {
                        { let mut m = lock(&model); m.user = Some(t.user.clone()); m.hub = Some(h.base.clone()); }
                        say(format!("Signed in to {} as {}.", h.base, t.user));
                        for p in Product::ALL {
                            if lock(&model).rows[idx(p)].code.is_some() { continue; }
                            match rt.block_on(h.mint(&t, p.id())) { Ok(code) => offer_for(&h, p, code), Err(e) => { lock(&model).rows[idx(p)].note = e.to_string(); } }
                        }
                        token = Some(t); hub = Some(h);
                    }
                    Err(e) => { lock(&model).error = Some(e.to_string()); }
                }
                repaint();
            }
            Cmd::Install(p, use_apt) => {
                let row = lock(&model).rows[idx(p)].clone();
                let (Some(h), Some(offer), Some(code)) = (hub.as_ref(), row.offer, row.code) else { continue };
                { let mut m = lock(&model); m.busy = Some(format!("Installing {} {} ...", p.label(), offer.version)); m.error = None; m.progress = None; }
                repaint();
                let prog = crate::own_program();
                let r = rt.block_on(flow::install(&env, &sys, h, &code, &offer, &Choices { use_apt }, prog.as_deref(), &report));
                {
                    let mut m = lock(&model);
                    m.busy = None; m.progress = None;
                    match &r { Ok(rec) => { m.finished = Some(format!("{} {} is installed.", p.label(), rec.version)); m.rows[idx(p)].code = None; } Err(e) => m.error = Some(e.to_string()) }
                    refresh(&env, &mut m);
                }
                // the code is used up: a new one for another go, when signed in
                if r.is_ok() {
                    lock(&model).rows[idx(p)].offer = None;
                    if let Some(t) = &token { if let Ok(code) = rt.block_on(h.mint(t, p.id())) { offer_for(h, p, code); } }
                }
                repaint();
            }
            Cmd::Uninstall(p) => {
                { let mut m = lock(&model); m.busy = Some(format!("Uninstalling {} ...", p.label())); m.error = None; }
                repaint();
                let r = flow::uninstall(&env, &sys, p, &report);
                let mut m = lock(&model);
                m.busy = None;
                match r { Ok(()) => m.finished = Some(format!("{} is uninstalled.", p.label())), Err(e) => m.error = Some(e.to_string()) }
                refresh(&env, &mut m);
                drop(m); repaint();
            }
        }
    }
    if let (Some(h), Some(t)) = (&hub, &token) { rt.block_on(h.revoke(t)); }
}

/// `smoke`: PGM_SETUP_SMOKE=<file.ppm> (a build check, as vr-desktop --smoke): the window renders for a moment, saves what
/// it shows there, says "SMOKE ok" and closes.
struct App { model: Shared, tx: mpsc::Sender<Cmd>, frames: u32, smoke: Option<String> }
impl App {
    fn smoke_step(&mut self, ctx: &egui::Context) {
        let Some(file) = self.smoke.clone() else { return };
        self.frames += 1;
        let shot = ctx.input(|i| i.raw.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = shot {
            let mut ppm = format!("P6\n{} {}\n255\n", img.size[0], img.size[1]).into_bytes();
            for p in &img.pixels { ppm.extend_from_slice(&[p.r(), p.g(), p.b()]); }
            let _ = std::fs::write(&file, ppm);
            println!("SMOKE ok {}x{} at {} pixels per point", img.size[0], img.size[1], ctx.pixels_per_point());
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if self.frames == 60 { ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default())); }
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.smoke_step(ctx);
        let mut m = lock(&self.model);
        let busy = m.busy.is_some();
        // the log under everything: at most a few lines high (a scroll area left to itself takes the whole window)
        egui::TopBottomPanel::bottom("log").resizable(false).show(ctx, |ui| {
            ui.add_space(4.0);
            if let Some((name, got, total)) = &m.progress { if *total > 0 { ui.add(egui::ProgressBar::new(*got as f32 / *total as f32).text(format!("{name}: {:.1} of {:.1} MB", *got as f64 / 1048576.0, *total as f64 / 1048576.0))); } }
            if let Some(b) = &m.busy { ui.horizontal(|ui| { ui.spinner(); ui.label(b); }); }
            if !m.log.is_empty() {
                egui::ScrollArea::vertical().max_height(150.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| { for l in &m.log { ui.label(egui::RichText::new(l).monospace().size(12.0)); } });
            }
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("PGM Setup {}", crate::VERSION)).weak().small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { if ui.add_enabled(!busy, egui::Button::new("Close")).clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); } });
            });
            ui.add_space(2.0);
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("PGM Setup");
            ui.label(egui::RichText::new("Installs, updates and uninstalls the team's programs, for you only (no admin rights needed).").weak());
            ui.add_space(6.0);
            if let Some(e) = &m.error { ui.colored_label(egui::Color32::from_rgb(0xd0, 0x40, 0x40), e); }
            if let Some(f) = &m.finished { ui.colored_label(egui::Color32::from_rgb(0x30, 0xa0, 0x50), f); }
            if let Some(p) = m.uninstall_only {
                let v = m.rows[idx(p)].installed.clone().unwrap_or_default();
                ui.add_space(8.0);
                if m.rows[idx(p)].removable {
                    ui.label(format!("Uninstall {} {v}?", p.label()));
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, egui::Button::new("Uninstall")).clicked() { let _ = self.tx.send(Cmd::Uninstall(p)); }
                        if ui.add_enabled(!busy, egui::Button::new("Cancel")).clicked() { ctx.send_viewport_cmd(egui::ViewportCommand::Close); }
                    });
                } else if m.finished.is_none() { ui.label(format!("{} is not installed with PGM Setup here.", p.label())); }
                return;
            }
            // where from: the stamp's hub, or an address and a sign-in
            match (&m.hub, &m.user) {
                (Some(h), Some(u)) => { ui.label(format!("From {h}, signed in as {u}.")); }
                (Some(h), None) => { ui.label(format!("From {h}.")); }
                _ => {}
            }
            if m.user.is_none() && m.signing.is_none() {
                ui.horizontal(|ui| {
                    ui.label(if m.hub.is_some() { "Sign in for the other programs:" } else { "Your VibeRoller address:" });
                    ui.add_enabled(!busy, egui::TextEdit::singleline(&mut m.hub_input).hint_text("https://...").desired_width(240.0));
                    if ui.add_enabled(!busy && !m.hub_input.trim().is_empty(), egui::Button::new("Sign in")).clicked() { let _ = self.tx.send(Cmd::SignIn(m.hub_input.clone())); }
                });
            }
            if let Some((code, url)) = m.signing.clone() {
                egui::Frame::group(ui.style()).show(ui, |ui| {
                    ui.label("Approve this sign-in on the page (your browser opens it; you are signed in there):");
                    ui.label(egui::RichText::new(&code).monospace().size(22.0).strong());
                    ui.horizontal(|ui| { if ui.button("Open the page again").clicked() { crate::open_url(&url); } ui.label(egui::RichText::new(&url).weak().small()); });
                });
            }
            ui.add_space(6.0);
            egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
                let mut order: Vec<Product> = Product::ALL.to_vec();
                if let Some(f) = m.focus { order.retain(|p| *p != f); order.insert(0, f); }
                for p in order {
                    let signed = m.user.is_some();
                    let row = &mut m.rows[idx(p)];
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(egui::RichText::new(p.label()).strong().size(16.0));
                        ui.label(egui::RichText::new(p.about()).weak());
                        ui.label(format!("Installed: {}{}", row.installed.as_deref().unwrap_or("no"), match &row.offer { Some(o) => format!("   ·   Available: {}", o.version), None => String::new() }));
                        ui.horizontal(|ui| {
                            if let Some(o) = &row.offer {
                                match flow::action(row.installed.as_deref(), &o.version) {
                                    // the same release, or a newer one, is there: no download; Repair puts it in again
                                    a @ ("current" | "newer") => {
                                        ui.label(egui::RichText::new(if a == "current" { "Up to date" } else { "Newer than the one on offer" }).strong());
                                        if ui.add_enabled(!busy, egui::Button::new("Repair").small()).on_hover_text("Puts the same version in again").clicked() { let _ = self.tx.send(Cmd::Install(p, row.apt_possible && row.use_apt)); }
                                    }
                                    a => {
                                        let verb = if a == "update" { "Update" } else { "Install" };
                                        if ui.add_enabled(!busy, egui::Button::new(format!("{verb} {}", o.version))).clicked() { let _ = self.tx.send(Cmd::Install(p, row.apt_possible && row.use_apt)); }
                                    }
                                }
                                if row.apt_possible { ui.checkbox(&mut row.use_apt, "with apt (asks for your password)"); }
                            } else if !signed && row.note.is_empty() {
                                ui.label(egui::RichText::new("Sign in (above) to install this.").weak());
                            }
                            if row.removable && ui.add_enabled(!busy, egui::Button::new("Uninstall")).clicked() { let _ = self.tx.send(Cmd::Uninstall(p)); }
                        });
                        if !row.note.is_empty() { ui.label(egui::RichText::new(&row.note).weak().italics()); }
                    });
                    ui.add_space(4.0);
                }
            });
        });
    }
}
