// hyprrotate - a simple tool to do display rotation
// Copyright (c) 2025 Phil Vachon
// See LICENSE in the source code distribution for license details

use hyprland::data::Monitors;
use hyprland::keyword::Keyword;
use hyprland::shared::HyprData;

use zbus::{Connection, proxy};
use futures_lite::stream::StreamExt;
use clap::Parser;

/// Create a proxy to access access the accelerometer status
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

/// Enum to carry around orientation as read from the accelerometer
/// for various purposes.
#[derive(Debug, Copy, Clone)]
enum Orientation {
    LeftUp = 0,
    BottomUp = 1,
    RightUp = 2,
    Normal = 3,
    Undefined = 4,
}

impl Orientation {
    /// Given a string from SensorProxy, convert it to an enum we can act on
    fn new(raw : &str) -> Orientation {
        println!("Orientation: {}", raw);
        match raw {
            "normal" => Orientation::Normal,
            "bottom-up" => Orientation::BottomUp,
            "left-up" => Orientation::LeftUp,
            "right-up" => Orientation::RightUp,
            "undefined" | _ => Orientation::Undefined,
        }
    }
}

/// Command line arguments and configuration for hyprrotate
#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
struct Args {
    /// Zero or more screens to rotate
    #[arg(num_args(0..), long)]
    screens: Vec<String>,

    /// Rotate the touch device. It doesn't look like hyprland has the notion of
    /// more than one, yet
    #[arg(long)]
    touch: bool,

    /// Tablet devices to rotate
    #[arg(num_args(0..), long)]
    tablets: Vec<String>,
}

/// Trigger a display orientation update
async fn update_display(display: &String, orient: &Orientation) -> Result<(), String> {
    println!("Rotating display {} to orientation {:?} ({})", display, orient, *orient as u32);

    Keyword::set("monitor", format!("{},transform,{}", display, *orient as u32)).map_err(|e| e.to_string())?;

    Ok(())
}

/// Trigger a touch device orientation update
async fn update_touch_device(orient: &Orientation) -> Result<(), String> {

    println!("Rotating touch device to orientation {:?}", orient);

    Keyword::set("input:touchdevice:transform", format!("{}", *orient as u32)).map_err(|e| e.to_string())?;

    Ok(())
}

async fn update_all(args: &Args, mon_ids: &Vec<String>, orient: &Orientation) -> Result<(), String> {
    for mon_id in mon_ids.iter() {
        update_display(&mon_id, &orient).await?;
    }

    if args.touch {
        update_touch_device(&orient).await?;
    }

    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    // Parse CLI arguments
    let args = Args::parse();

    // Create the proxy for the sensor DBus interface
    let conn = Connection::system().await.map_err(|e| e.to_string())?;
    let proxy = SensorProxy::new(&conn).await.map_err(|e| e.to_string())?;

    let monitors = Monitors::get().map_err(|e| e.to_string())?;

    // Get the initial orientation of the display
    proxy.claim_accelerometer().await.map_err(|e| e.to_string())?;
    let initial_orientation = Orientation::new(
        &proxy.accelerometer_orientation().await.map_err(|e| e.to_string())?);

    println!("Initial orientation: {:?}", initial_orientation);

    // Ensure the monitor(s) specified are real
    let mon_ids_r : Result<Vec<String>, String> = args.screens.iter().map(|name| -> Result<String, String> {
        match monitors.iter().find(|&monitor| monitor.name == *name) {
            Some(v) => Ok(v.name.clone()),
            _ => Err(format!("Unable to find display '{}'", name)),
        }
    }).collect();

    let mon_ids = mon_ids_r?;

    println!("Display mappings: {:?}", mon_ids);

    // Force an initial update before we wait on accelerometer events
    update_all(&args, &mon_ids, &initial_orientation).await.map_err(|e| e.to_string())?;

    // Handle the input stream of accelerometer events
    let mut stream = proxy.receive_accelerometer_orientation_changed().await;
    while let Some(v) = stream.next().await {
        let orientation = match v.get().await {
            // Convert the orientation to an enum, for sanity
            Ok(o) => Orientation::new(&o),
            _ => panic!("Unexpected Dbus message"),
        };

        // Let Hyprland know the orientation changed; update the display/digitizer
        update_all(&args, &mon_ids, &orientation).await.map_err(|e| e.to_string())?
    }

    // Clear our hold on the accelerometer
    proxy.release_accelerometer().await.map_err(|e| e.to_string())?;

    Ok(())
}
