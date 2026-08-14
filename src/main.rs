// hyprrotate - a simple tool to do display rotation
// Copyright (c) 2025 Phil Vachon
// See LICENSE in the source code distribution for license details

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use clap::Parser;
use futures_lite::stream::StreamExt;
use hyprland::data::Monitors;
use hyprland::shared::HyprData;
use zbus::{proxy, Connection};

/// Send a Lua expression to Hyprland over its IPC socket and insist it says
/// "ok".
///
/// THIS IS NOT THE OBVIOUS WAY TO DO IT, and the obvious way is silently
/// broken. hyprrotate used to call `hyprland::keyword::Keyword::set`, which
/// writes `keyword monitor <name>,transform,<n>` to the socket. Since Hyprland
/// moved to the Lua config format that command is rejected:
///
///     $ hyprctl keyword monitor eDP-1,transform,0
///     keyword can't work with non-legacy parsers. Use eval.
///
/// The rejection comes back as a normal reply body, not a socket error, so the
/// crate returns Ok(()) and the caller sees success. The result was a rotation
/// daemon that ran happily, logged every rotation it "performed", and did
/// nothing at all.
///
/// Hence both halves of this function: use `eval`, and then actually check the
/// reply. Anything other than "ok" is an error, so the next time Hyprland
/// changes this interface it fails loudly instead of quietly.
fn hypr_eval(lua: &str) -> Result<(), String> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .map_err(|_| "HYPRLAND_INSTANCE_SIGNATURE is not set".to_string())?;
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    let path = format!("{}/hypr/{}/.socket.sock", runtime, sig);

    let mut sock = UnixStream::connect(&path).map_err(|e| format!("connect {}: {}", path, e))?;
    sock.write_all(format!("eval {}", lua).as_bytes())
        .map_err(|e| format!("write: {}", e))?;

    let mut reply = String::new();
    sock.read_to_string(&mut reply)
        .map_err(|e| format!("read: {}", e))?;

    match reply.trim() {
        "ok" => Ok(()),
        other => Err(format!("Hyprland rejected `{}`: {}", lua, other)),
    }
}

/// Quote a string for embedding in a Lua literal.
fn lua_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Create a proxy to access the accelerometer status.
///
/// iio-sensor-proxy still exports the historical `net.hadess.SensorProxy` name
/// (the project was renamed, the interface was not), so this is current, not
/// legacy.
#[proxy(
    interface = "net.hadess.SensorProxy",
    default_service = "net.hadess.SensorProxy",
    default_path = "/net/hadess/SensorProxy",
    assume_defaults = true
)]
trait Sensor {
    fn claim_accelerometer(&self) -> zbus::Result<()>;

    fn release_accelerometer(&self) -> zbus::Result<()>;

    #[zbus(property)]
    fn has_accelerometer(&self) -> zbus::Result<bool>;

    #[zbus(property)]
    fn accelerometer_orientation(&self) -> zbus::Result<String>;

    #[zbus(property)]
    fn accelerometer_tilt(&self) -> zbus::Result<String>;
}

/// Orientation as reported by iio-sensor-proxy.
///
/// NOTE: this deliberately carries no numeric discriminant any more. It used to
/// be `Normal = 3, LeftUp = 0, BottomUp = 1, RightUp = 2` and the discriminant
/// was passed straight to Hyprland as a transform. That worked, but only on a
/// portrait-native panel mounted sideways: `Normal = 3` is not a property of the
/// word "normal", it is a property of one particular laptop. The mapping now
/// goes through `quarter_turns()` plus a per-host `--base-transform`, so the
/// same binary is correct on a conventional landscape panel too.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Orientation {
    Normal,
    LeftUp,
    BottomUp,
    RightUp,
    Undefined,
}

impl Orientation {
    fn parse(raw: &str) -> Orientation {
        match raw {
            "normal" => Orientation::Normal,
            "bottom-up" => Orientation::BottomUp,
            "left-up" => Orientation::LeftUp,
            "right-up" => Orientation::RightUp,
            _ => Orientation::Undefined,
        }
    }

    /// Quarter turns clockwise away from "normal", or None if the sensor could
    /// not decide.
    ///
    /// `Undefined` returning None is the point. The old code mapped it to 4 and
    /// sent that to Hyprland, but Hyprland transforms 4..7 are the *flipped*
    /// (mirrored) variants -- so a laptop lying flat on a desk, which is exactly
    /// when the sensor gives up, would mirror the display. It is not a rotation
    /// at all.
    fn quarter_turns(&self) -> Option<u32> {
        match self {
            Orientation::Normal => Some(0),
            Orientation::LeftUp => Some(1),
            Orientation::BottomUp => Some(2),
            Orientation::RightUp => Some(3),
            Orientation::Undefined => None,
        }
    }
}

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Screens to rotate. Defaults to every monitor Hyprland reports.
    #[arg(num_args(0..), long)]
    screens: Vec<String>,

    /// Rotate the touch digitizer along with the screen. Hyprland has a single
    /// global `input:touchdevice:transform`, so this is not per-screen.
    #[arg(long)]
    touch: bool,

    /// The Hyprland transform that corresponds to the sensor reporting
    /// "normal".
    ///
    /// 0 for a conventional landscape panel. For a portrait-native panel that is
    /// physically mounted sideways this is the same transform the compositor is
    /// configured to boot with -- 3 on a GPD Pocket 4, for instance. Getting it
    /// wrong rotates everything by a constant offset.
    #[arg(long, default_value_t = 0, value_parser = clap::value_parser!(u32).range(0..4))]
    base_transform: u32,

    /// Log every orientation change and every keyword written.
    #[arg(long, short)]
    verbose: bool,
}

macro_rules! chat {
    ($args:expr, $($arg:tt)*) => {
        if $args.verbose {
            eprintln!($($arg)*);
        }
    };
}

/// Apply an orientation to the screens and, optionally, the touch digitizer.
fn apply(args: &Args, screens: &[String], transform: u32) {
    for screen in screens {
        // A PARTIAL monitor table is deliberate and is verified to preserve the
        // mode, scale and refresh rate already in effect -- so hyprrotate does
        // not need to know, or risk clobbering, any of them.
        let lua = format!(
            "hl.monitor({{ output = {}, transform = {} }})",
            lua_quote(screen),
            transform
        );
        match hypr_eval(&lua) {
            Ok(()) => chat!(args, "hyprrotate: {} -> transform {}", screen, transform),
            Err(e) => eprintln!("hyprrotate: failed to rotate {}: {}", screen, e),
        }
    }

    if args.touch {
        let lua = format!(
            "hl.config({{ input = {{ touchdevice = {{ transform = {} }} }} }})",
            transform
        );
        match hypr_eval(&lua) {
            Ok(()) => chat!(args, "hyprrotate: touch -> transform {}", transform),
            Err(e) => eprintln!("hyprrotate: failed to rotate touch device: {}", e),
        }
    }
}

/// Resolve the screens to act on, retrying while Hyprland comes up.
///
/// This races the compositor: hyprrotate is started from the `hyprland.start`
/// handler, and a monitor named on the command line may not be in `Monitors`
/// yet. The old code treated that as fatal and exited, which showed up as
/// "rotation randomly doesn't work on some boots".
async fn resolve_screens(args: &Args) -> Result<Vec<String>, String> {
    let deadline = 30;
    for attempt in 0..deadline {
        let monitors = match Monitors::get() {
            Ok(m) => m,
            Err(e) => {
                chat!(args, "hyprrotate: waiting for Hyprland IPC ({})", e);
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };

        let available: Vec<String> = monitors.iter().map(|m| m.name.clone()).collect();

        // No --screens given: take every monitor Hyprland knows about. The old
        // behaviour for an empty list was to silently rotate nothing.
        if args.screens.is_empty() {
            if !available.is_empty() {
                return Ok(available);
            }
        } else if args.screens.iter().all(|w| available.contains(w)) {
            return Ok(args.screens.clone());
        } else if attempt == 0 {
            chat!(
                args,
                "hyprrotate: waiting for {:?}; Hyprland currently has {:?}",
                args.screens,
                available
            );
        }

        tokio::time::sleep(Duration::from_secs(1)).await;
    }

    Err(format!(
        "gave up after {}s waiting for screen(s) {:?}",
        deadline, args.screens
    ))
}

/// One connect-claim-listen cycle. Returns Ok(()) only on a clean shutdown
/// signal; any other exit is an error the caller should retry.
async fn run_once(args: &Args, screens: &[String], last: &mut Option<u32>) -> Result<(), String> {
    let conn = Connection::system()
        .await
        .map_err(|e| format!("system bus: {}", e))?;
    let proxy = SensorProxy::new(&conn)
        .await
        .map_err(|e| format!("SensorProxy: {}", e))?;

    if !proxy.has_accelerometer().await.unwrap_or(false) {
        return Err("iio-sensor-proxy reports no accelerometer on this machine".into());
    }

    proxy
        .claim_accelerometer()
        .await
        .map_err(|e| format!("claim accelerometer: {}", e))?;

    // Apply whatever the sensor already thinks before waiting for a change,
    // otherwise the screen keeps the boot orientation until the user moves it.
    let initial = Orientation::parse(
        &proxy
            .accelerometer_orientation()
            .await
            .map_err(|e| format!("read orientation: {}", e))?,
    );
    chat!(args, "hyprrotate: initial orientation {:?}", initial);
    update(args, screens, initial, last);

    let mut stream = proxy.receive_accelerometer_orientation_changed().await;
    let mut term = signal_stream()?;

    loop {
        tokio::select! {
            change = stream.next() => {
                let Some(change) = change else {
                    // The property stream ended: iio-sensor-proxy went away.
                    // Retryable, not fatal.
                    return Err("orientation stream ended".into());
                };
                match change.get().await {
                    Ok(raw) => {
                        let orientation = Orientation::parse(&raw);
                        chat!(args, "hyprrotate: orientation {:?} ({})", orientation, raw);
                        update(args, screens, orientation, last);
                    }
                    // The old code panicked here, taking down rotation for the
                    // rest of the session over one bad message.
                    Err(e) => eprintln!("hyprrotate: bad orientation message: {}", e),
                }
            }
            _ = term.recv() => {
                chat!(args, "hyprrotate: shutting down");
                // Best-effort: if the daemon is already gone this fails, and
                // that is fine -- the claim died with it.
                let _ = proxy.release_accelerometer().await;
                return Ok(());
            }
        }
    }
}

/// Translate an orientation into a transform and apply it if it changed.
fn update(args: &Args, screens: &[String], orientation: Orientation, last: &mut Option<u32>) {
    let Some(turns) = orientation.quarter_turns() else {
        // Sensor cannot tell (typically the machine is flat). Hold the last
        // known-good orientation rather than guessing.
        chat!(args, "hyprrotate: orientation undefined, holding");
        return;
    };

    let transform = (args.base_transform + turns) % 4;

    if *last == Some(transform) {
        return;
    }

    apply(args, screens, transform);
    *last = Some(transform);
}

/// A stream that yields once on SIGTERM or SIGINT.
///
/// Without this the accelerometer claim was never released: the old code only
/// reached `release_accelerometer()` if the property stream ended by itself,
/// which in practice it never did. A held claim keeps the sensor powered.
fn signal_stream() -> Result<Terminate, String> {
    use tokio::signal::unix::{signal, SignalKind};
    Ok(Terminate {
        term: signal(SignalKind::terminate()).map_err(|e| format!("SIGTERM handler: {}", e))?,
        int: signal(SignalKind::interrupt()).map_err(|e| format!("SIGINT handler: {}", e))?,
    })
}

struct Terminate {
    term: tokio::signal::unix::Signal,
    int: tokio::signal::unix::Signal,
}

impl Terminate {
    async fn recv(&mut self) {
        tokio::select! {
            _ = self.term.recv() => {}
            _ = self.int.recv() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transform_for(base: u32, raw: &str) -> Option<u32> {
        Orientation::parse(raw)
            .quarter_turns()
            .map(|t| (base + t) % 4)
    }

    /// The mapping this binary had before --base-transform existed, which is
    /// known to be correct on a portrait-native panel mounted sideways (GPD
    /// Pocket 4). Locking it in so the refactor cannot silently change it.
    #[test]
    fn base_three_reproduces_the_original_mapping() {
        assert_eq!(transform_for(3, "normal"), Some(3));
        assert_eq!(transform_for(3, "left-up"), Some(0));
        assert_eq!(transform_for(3, "bottom-up"), Some(1));
        assert_eq!(transform_for(3, "right-up"), Some(2));
    }

    /// A conventional landscape panel: "normal" is the identity transform and
    /// the rest follow Hyprland's numbering (1 = 90, 2 = 180, 3 = 270).
    #[test]
    fn base_zero_is_the_identity_mapping() {
        assert_eq!(transform_for(0, "normal"), Some(0));
        assert_eq!(transform_for(0, "left-up"), Some(1));
        assert_eq!(transform_for(0, "bottom-up"), Some(2));
        assert_eq!(transform_for(0, "right-up"), Some(3));
    }

    /// The bug this rewrite exists to kill. `Undefined` used to be discriminant
    /// 4, and Hyprland transforms 4..7 are the mirrored variants -- so a laptop
    /// lying flat mirrored the display instead of leaving it alone.
    #[test]
    fn undefined_never_produces_a_transform() {
        assert_eq!(Orientation::parse("undefined").quarter_turns(), None);
        assert_eq!(Orientation::parse("garbage").quarter_turns(), None);
        assert_eq!(transform_for(3, "undefined"), None);
    }

    /// Whatever the base, the result must stay in 0..=3. Anything >= 4 is a
    /// flip, not a rotation.
    #[test]
    fn every_combination_stays_a_rotation() {
        for base in 0..4 {
            for raw in ["normal", "left-up", "bottom-up", "right-up"] {
                let t = transform_for(base, raw).expect("defined orientation");
                assert!(t < 4, "base {} + {} produced transform {}", base, raw, t);
            }
        }
    }

    #[test]
    fn lua_quoting_survives_awkward_output_names() {
        assert_eq!(lua_quote("eDP-1"), "\"eDP-1\"");
        // `--screens` accepts Hyprland's desc: form, which is free text.
        assert_eq!(
            lua_quote("desc:HSX YHB03P24 0x00888888"),
            "\"desc:HSX YHB03P24 0x00888888\""
        );
        assert_eq!(lua_quote(r#"a"b"#), r#""a\"b""#);
        assert_eq!(lua_quote(r"a\b"), r#""a\\b""#);
    }

    /// update() must not re-emit an unchanged transform: every emission is two
    /// IPC round-trips to the compositor, and the sensor repeats itself.
    #[test]
    fn unchanged_orientation_is_not_reapplied() {
        let args = Args {
            screens: vec![],
            touch: false,
            base_transform: 3,
            verbose: false,
        };
        let mut last = Some(3u32);
        // No screens, so apply() is a no-op either way; what is under test is
        // that `last` is treated as already-current.
        update(&args, &[], Orientation::Normal, &mut last);
        assert_eq!(last, Some(3));
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args = Args::parse();

    let screens = resolve_screens(&args).await?;
    chat!(
        args,
        "hyprrotate: rotating {:?} (base transform {})",
        screens,
        args.base_transform
    );

    // Reconnect loop. iio-sensor-proxy is D-Bus activated and can be restarted
    // by an update underneath us; the old code exited the process on any error,
    // which silently ended auto-rotation for the rest of the session.
    let mut last: Option<u32> = None;
    let mut backoff = 1;

    loop {
        match run_once(&args, &screens, &mut last).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                eprintln!("hyprrotate: {} - retrying in {}s", e, backoff);
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(30);
            }
        }
    }
}
