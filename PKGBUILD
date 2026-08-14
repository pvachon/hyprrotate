# Maintainer: Phil Vachon <phil@security-embedded.com>
#
# This PKGBUILD builds the source tree it sits in, rather than fetching a
# release tarball: hyprrotate is a personal tool and the checkout is the source
# of truth. Build and install with:
#
#     makepkg -si
#
# from this directory. `source=()` is intentional, and so is the absence of
# checksums -- there is nothing downloaded to verify.
#
# Every function cd's to "$startdir" first. That is NOT boilerplate: with an
# empty source array makepkg still points $srcdir at ./src, and ./src is this
# project's Rust source directory. Without the cd, cargo builds inside src/ and
# scatters a target/ tree in there, and package() cannot find LICENSE at all.
#
# The consequence to be aware of: the build runs against the working tree,
# uncommitted changes included. Commit before packaging if you care which
# revision you installed.

pkgname=hyprrotate
pkgver=0.2.0
pkgrel=1
pkgdesc='Rotate Hyprland outputs and touch input from an accelerometer'
url='https://github.com/pvachon/hyprrotate'
license=('MIT')
arch=('x86_64' 'aarch64')
makedepends=('cargo')
# iio-sensor-proxy owns the net.hadess.SensorProxy D-Bus name this talks to.
# hyprland is a runtime peer rather than a library dependency -- hyprrotate
# drives it over its IPC socket -- but without it the tool has nothing to do.
depends=('iio-sensor-proxy' 'hyprland')
source=()
b2sums=()

prepare() {
    cd "$startdir"
    export RUSTUP_TOOLCHAIN=stable
    cargo fetch --locked --target "$(rustc -vV | sed -n 's/host: //p')"
}

build() {
    cd "$startdir"
    export RUSTUP_TOOLCHAIN=stable
    export CARGO_TARGET_DIR=target
    cargo build --frozen --release --all-features
}

check() {
    cd "$startdir"
    export RUSTUP_TOOLCHAIN=stable
    export CARGO_TARGET_DIR=target
    # Covers the orientation -> transform mapping, which is the part that was
    # historically wrong (Undefined used to become transform 4, a mirror).
    cargo test --frozen --release --all-features
}

package() {
    cd "$startdir"
    install -Dm0755 -t "$pkgdir/usr/bin/" "target/release/$pkgname"
    install -Dm0644 LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
    install -Dm0644 README.md "$pkgdir/usr/share/doc/$pkgname/README.md"
}
