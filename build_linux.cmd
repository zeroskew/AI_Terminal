@echo off
rem Builds the Linux version on Windows.
rem     build_linux.cmd              dist\ai_terminal (the program) and dist\ai_terminal-linux-x86_64.zip
rem     build_linux.cmd <folder>     only the zip, into that folder (for build_publish_exe.cmd)
rem Needs Rust (rustup) and Python 3. cargo-zigbuild and Zig (the C compiler and linker for
rem Linux) are installed on the first run, into target\linux-tools only.
rem The build can't be run or tested here: that takes Linux (a PC, a VM or WSL).
setlocal
cd /d "%~dp0"

rem The oldest glibc it runs on (2.35: Ubuntu 22.04 and newer; Fedora and Arch are past it).
set "TARGET=x86_64-unknown-linux-gnu"
set "GLIBC=2.35"

set "OUTDIR=%~1"
if "%OUTDIR%"=="" set "OUTDIR=%~dp0dist"
if not exist "%OUTDIR%" mkdir "%OUTDIR%" || (echo Can't create "%OUTDIR%" & exit /b 1)
set "ZIP=%OUTDIR%\ai_terminal-linux-x86_64.zip"
if exist "%ZIP%" del "%ZIP%"
if exist "%ZIP%" (echo Can't replace "%ZIP%" & exit /b 1)

rem ready.txt is written last, so an interrupted install is done again.
set "TOOLS=%~dp0target\linux-tools"
set "PINNED=cargo-zigbuild==0.25.0 ziglang==0.17.1"
set "HAVE="
if exist "%TOOLS%\ready.txt" set /p HAVE=<"%TOOLS%\ready.txt"
if not "%HAVE%"=="%PINNED%" (
    echo Installing %PINNED% into target\linux-tools...
    python -m venv --clear "%TOOLS%" || (echo Python 3 is needed: https://www.python.org & exit /b 1)
    "%TOOLS%\Scripts\python.exe" -m pip install -q --disable-pip-version-check %PINNED% || (echo Tool install FAILED. & exit /b 1)
    >"%TOOLS%\ready.txt" echo %PINNED%
)
rustup target add %TARGET% || (echo Can't add the Linux target to Rust. & exit /b 1)

set "PATH=%TOOLS%\Scripts;%PATH%"
set "CARGO_ZIGBUILD_ZIG_PATH=%TOOLS%\Lib\site-packages\ziglang\zig.exe"
set "CARGO_TARGET_DIR=%~dp0target"
cargo zigbuild --release --target %TARGET%.%GLIBC% || (echo Linux build FAILED. & exit /b 1)

rem AI_TERMINAL_VERSION is set by build_publish_exe.cmd: the zip must have that version.
"%TOOLS%\Scripts\python.exe" tools\package_linux.py "%ZIP%" "target\%TARGET%\release\ai_terminal" %AI_TERMINAL_VERSION% || (echo Linux zip FAILED. & exit /b 1)
for %%f in ("%ZIP%") do echo %%~ff  (%%~zf bytes)
if not "%~1"=="" exit /b 0

copy /y "target\%TARGET%\release\ai_terminal" "%OUTDIR%\ai_terminal" >nul || (echo Could not copy the program into dist\ & exit /b 1)
for %%f in ("%OUTDIR%\ai_terminal") do echo %%~ff  (%%~zf bytes)
exit /b 0
