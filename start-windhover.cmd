@echo off
setlocal
set "ROOT=%~dp0"

if not exist "%ROOT%src-tauri\target\release\windhover.exe" (
  echo Windhover has not been built yet.
  echo Run: npm install ^&^& npm run desktop:build
  exit /b 1
)

rem Keep local data beside the project so the preview also works from
rem restricted automation shells. Remove this line to use per-user AppData.
if not defined WINDHOVER_DATA_DIR set "WINDHOVER_DATA_DIR=%ROOT%.windhover-data"

start "" "%ROOT%src-tauri\target\release\windhover.exe"
endlocal

