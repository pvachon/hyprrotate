# hyprrotate

A small utility that uses `iio-sensor-proxy` to send screen rotation commands
to Hyprland via the `hyprctl` RPC. In theory, this should be low configuration
for any given laptop.

## Building

Build with `cargo`. The resulting binary can be put in `/usr/bin` or somewhere
similar. Don't overthink it.

## Usage

To use `hyprrotate` invoke it with one or more of the following parameters:

 * `--screens <SCREENS>,...` - specify one or more screens to rotate when
   accelerometer events occur.
 * `--touch` - if your target screen(s) have a touch digitizer, rotate their
   input matrix appropriately.

### Integrating into Hyprland

Invoke in your `hyprland.conf` file, using an `exec-once` command. Specify the
appropriate command line arguments per the above.

## Example

For my GPD Pocket 4, use the following:
```
exec-once = hyprrotate --screens eDP-1 --touch
```

