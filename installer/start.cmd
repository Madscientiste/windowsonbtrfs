@echo off
rem The small Windows runs this first. The stick has no fixed letter, so look for it.
wpeinit
for %%d in (C D E F G H I J K L M N O P) do if exist %%d:\wob\start.cmd call %%d:\wob\start.cmd
