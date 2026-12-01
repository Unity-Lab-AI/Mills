# VibeRoller native (Rust)

One Cargo workspace for the Rust side of VibeRoller. Since 5.0.0 most of the code is in reusable libraries
(`crates/pgm-*-internal`, names and order: `crates/NAMES.md`); the programs are thin around them:

- `crates/vr-hub`: the hub in front of the JavaScript one (its routes, its state, the `ChatHost` / `AiHub` traits)
- `crates/vr-host`: the AI host program (control app, install, Windows service; the job loop is pgm-ai-internal's)
- `crates/vr-desktop`: the desktop app (Tauri). It also carries **Desktop Unity**: a see-through child window over the
  app's window (`ui/companion.html` / `.js`, built-in clips in `ui/companion/`), hidden while the app is minimised,
  and the scripts that film her looks on that PC (`companion-look.py`, `companion-do.py`, `companion-clips.py`, run
  hidden with the image engine's Python). `vr-desktop --companion <move> [--look <text>]` gives her an order from a
  terminal; Settings → App → Desktop Unity has On / Off, her look, "Tell her" and Reset.
- `crates/vr-setup`: **PGM Setup** (`pgm-setup`, `pgm-setup.exe`): one native installer (an egui window, or the
  terminal with no display or `--text`) for Jcode PGM, Jcode PGM Desktop, the AI host and the VibeRoller app: install,
  update, uninstall, per user, no admin. Its logic is `pgm-dist-internal`'s `setup` module. The hub serves it from
  `dist/<target>/` with a single-use install code stamped at its end (`GET /install/<code>/setup?os=`), so a
  double-click just works; without one it asks for the hub and signs in with a device code. On Windows it adds an
  Apps & features entry (HKCU) that runs `pgm-setup --uninstall <product>`.
- Every program the native code starts on Windows is started without a console window (`CREATE_NO_WINDOW`), so no
  black boxes flash up.
- `crates/vr-core`: re-exports only, so older `vr_core::…` paths keep working

Building and testing:
- Toolchain: rustup in user space for the hub's account, plus the `x86_64-pc-windows-gnu` target and a mingw-w64
  linker for Windows builds.
- `sh build.sh check` checks both targets; `cargo build --release` (Linux), `cargo build --release --target
  x86_64-pc-windows-gnu` (Windows).
- `cargo test --workspace --exclude vr-desktop`. The regression suite (`node bridge/test/regress.js`, also with
  `--rust-hub`) decides what ships.
- Build output (`native/target/`) is never committed.
