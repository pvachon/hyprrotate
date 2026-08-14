# hyprrotate

A small daemon that reads the accelerometer via `iio-sensor-proxy` and rotates
Hyprland's outputs — and, optionally, the touch digitizer — to match.

## Building

```sh
makepkg -si
```

The PKGBUILD builds the checkout it sits in; see the comments at the top of it.
Plain `cargo build --release` works too.

## Usage

```
hyprrotate [--screens NAME...] [--touch] [--base-transform 0..3] [--verbose]
```

* `--screens <NAME>...` — outputs to rotate. **Defaults to every monitor
  Hyprland reports.** Named outputs that do not exist yet are waited for, up to
  30s, because this normally starts from Hyprland's own autostart and races the
  compositor's monitor setup.
* `--touch` — rotate the touch digitizer too. Hyprland exposes a single global
  `input:touchdevice:transform`, so this is not per-screen.
* `--base-transform <0..3>` — **the transform that corresponds to the sensor
  saying "normal"**, i.e. the panel held the way its bezel says is up. See
  below; getting it wrong rotates everything by a constant offset.
* `--verbose` — log each orientation change and each keyword written, to stderr.

### `--base-transform`, and why it exists

On a conventional laptop the panel is landscape-native and `normal` means "no
rotation", so `--base-transform 0` (the default) is right.

On a device like the GPD Pocket 4 the panel is **portrait-native** (1600x2560)
and physically mounted sideways in the chassis. The compositor has to apply
`transform = 3` just to put the desktop the right way up, and that is also what
the sensor calls `normal`. So:

```sh
hyprrotate --screens eDP-1 --base-transform 3 --touch
```

The rest of the mapping is derived: each quarter turn away from `normal` adds
one to the transform, modulo 4.

| sensor | `--base-transform 0` | `--base-transform 3` |
| --- | --- | --- |
| `normal` | 0 | 3 |
| `left-up` | 1 | 0 |
| `bottom-up` | 2 | 1 |
| `right-up` | 3 | 2 |

`undefined` — which is what the sensor reports when the machine is lying flat —
produces **no** transform at all; the last known orientation is held. (Earlier
versions mapped it to transform 4. Hyprland transforms 4–7 are the *mirrored*
variants, so putting the laptop flat on a desk flipped the display.)

### How it talks to Hyprland

Since **0.2.0** hyprrotate sends Lua over Hyprland's IPC socket:

```
eval hl.monitor({ output = "eDP-1", transform = 3 })
eval hl.config({ input = { touchdevice = { transform = 3 } } })
```

Earlier versions used `hyprctl keyword`, via the `hyprland` crate's
`Keyword::set`. **That is silently broken under the Lua config format.**
Hyprland replies:

```
keyword can't work with non-legacy parsers. Use eval.
```

and because that arrives as an ordinary reply body rather than a socket error,
the crate returns `Ok(())`. The daemon logged every rotation it "performed" and
changed nothing. If you are on 0.1.x and rotation appears dead, this is why.

hyprrotate now checks that the reply is exactly `ok`, so the next interface
change fails loudly instead.

The monitor table is deliberately partial — only `output` and `transform`. That
is verified to leave the mode, scale and refresh rate untouched, so hyprrotate
never needs to know them.

### Integrating into Hyprland

Start it from the `hyprland.start` handler. Running it under `systemd-run`
rather than bare gets it restarted if it ever dies:

```lua
hl.on("hyprland.start", function()
    hl.exec_cmd(
        "systemd-run --user --collect --unit=hyprrotate " ..
        "--property=Restart=on-failure --property=RestartSec=2 " ..
        "-- hyprrotate --screens eDP-1 --base-transform 3 --touch")
end)
```

The legacy hyprlang form still works:

```
exec-once = hyprrotate --screens eDP-1 --base-transform 3 --touch
```

## Behaviour notes

* The accelerometer claim is released on `SIGTERM`/`SIGINT`, so stopping the
  unit does not leave the sensor powered.
* If `iio-sensor-proxy` restarts or drops off the bus, hyprrotate reconnects
  with exponential backoff (1s → 30s) instead of exiting.
* An orientation that resolves to the transform already applied is not
  re-emitted; the sensor repeats itself and each emission is two IPC round
  trips.
