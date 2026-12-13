@echo off
cd /d "%~dp0"
where python >nul 2>&1
if errorlevel 1 (
    echo Install Python 3.10 or newer from python.org and enable Add Python to PATH.
    pause
    exit /b 1
)
python "%~dp0benchdesk.py"
if errorlevel 1 pause
