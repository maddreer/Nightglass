@echo off
setlocal
cd /d "%~dp0"
where cargo >nul 2>nul
if errorlevel 1 (
  echo Rust isn't installed. Get it from https://rustup.rs, then run this again.
  echo If its installer offers the Visual Studio C++ Build Tools, say yes.
  pause
  exit /b 1
)
echo Building. The first time takes several minutes.
cargo build --release
if errorlevel 1 (
  echo.
  echo The build failed. Copy the red error text above and send it to Claude.
  pause
  exit /b 1
)
if not exist app mkdir app
copy /y target\release\nightglass.exe app\nightglass.exe >nul
if errorlevel 1 (
  echo Couldn't replace app\nightglass.exe. Quit the player if it's open, then run this again.
  pause
  exit /b 1
)
echo Done. Your player is app\nightglass.exe
start "" app\nightglass.exe
