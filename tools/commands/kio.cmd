@echo off
if not exist "%~dp0..\..\kio-rs\target\debug\kio.exe" (
    echo Missing kio in this checkout. From its root, run kio-ci exec --toolchain=rust -- cargo build --locked --manifest-path kio-rs/Cargo.toml --bin kio 1>&2
    exit /b 127
)
"%~dp0..\..\kio-rs\target\debug\kio.exe" %*
