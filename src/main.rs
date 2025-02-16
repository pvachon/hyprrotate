use hyprland::data::{Monitor, Monitors};
use hyprland::keyword::Keyword;
use hyprland::shared::{HyprData, HyprDataActive};

use zbus::{Connection, proxy};
use futures_lite::stream::StreamExt;
use clap::Parser;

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

#[derive(Debug, Copy, Clone)]
enum Orientation {
    Normal = 0,
    LeftUp = 1,
    BottomUp = 2,
    RightUp = 3,
    Undefined = 4,
}

impl Orientation {
    /// Given a string from SensorProxy, convert it to an enum we can act on
    fn new(raw : &str) -> Orientation {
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

    /// Zero or more touch devices to rotate
    #[arg(long)]
    touch: bool,

    #[arg(num_args(0..), long)]
    /// Tablet devices to rotate
    tablets: Vec<String>,
}

async fn update_display(display: &str, orient: &Orientation) -> Result<(), String> {
    println!("Rotating display {} to orientation {:?}", display, orient);

    Keyword::set("monitor", format!("{},transform,{}", display, *orient as u32)).map_err(|e| e.to_string())?;

    Ok(())
}

async fn update_touch_device(orient: &Orientation) -> Result<(), String> {

    println!("Rotating touch device to orientation {:?}", orient);

    Keyword::set("input:touchdevice:transform", format!("{}", *orient as u32)).map_err(|e| e.to_string())?;

    Ok(())
}

async fn update_all(args: &Args, orient: &Orientation) -> Result<(), String> {
    for screen in args.screens.iter() {
        update_display(&screen, &orient).await?;
    }

    if args.touch {
        update_touch_device(&orient).await?;
    }

    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args = Args::parse();

    let conn = Connection::system().await.map_err(|e| e.to_string())?;
    let proxy = SensorProxy::new(&conn).await.map_err(|e| e.to_string())?;

    println!("{:#?}", args);

    println!("{:#?}", Monitor::get_active().map_err(|e| e.to_string())?);
    println!("{:#?}", Monitors::get().map_err(|e| e.to_string())?);

    println!("Attempting to claim accelerometer.");
    proxy.claim_accelerometer().await.map_err(|e| e.to_string())?;
    let initial_orientation = Orientation::new(
        &proxy.accelerometer_orientation().await.map_err(|e| e.to_string())?);

    update_all(&args, &initial_orientation).await.map_err(|e| e.to_string())?;

    println!("Initial orientation: {:?}", initial_orientation);


    let mut stream = proxy.receive_accelerometer_orientation_changed().await;
    while let Some(v) = stream.next().await {
        let orientation = match v.get().await {
            Ok(o) => Orientation::new(&o),
            _ => panic!("Unexpected Dbus message"),
        };

        // Let Hyprland know the orientation changed
        update_all(&args, &orientation).await.map_err(|e| e.to_string())?
    }

    proxy.release_accelerometer().await.map_err(|e| e.to_string())?;

    Ok(())
}
