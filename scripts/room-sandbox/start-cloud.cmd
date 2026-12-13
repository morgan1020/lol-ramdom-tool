@echo off
setlocal
pushd "%~dp0..\.." || exit /b 1
call npm run room:sandbox -- --cloud
set "result=%errorlevel%"
popd
if not "%result%"=="0" pause
exit /b %result%
