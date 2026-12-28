@echo off
rem The small Windows calls this from the wob folder of the stick.
cd /d "%~dp0"
start "" /wait stick.exe
if errorlevel 1 (
    echo The screens stopped with an error. Log: X:\wob-install.log
    cmd /k
)
wpeutil reboot
