@echo off
if not exist "%~dp0..\..\ci\target\debug\kio-ci.exe" (
    echo Missing kio-ci in this checkout. From its root, run .\ci\bootstrap.ps1 1>&2
    exit /b 127
)
"%~dp0..\..\ci\target\debug\kio-ci.exe" %*
