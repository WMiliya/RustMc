@echo off
cd /d "%~dp0"
cargo run --release --locked -- %*
if errorlevel 1 pause
