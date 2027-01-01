@echo off
setlocal
pushd "%~dp0.." || exit /b 1
if not exist target\release mkdir target\release
if /I "%~1"=="--compiled" goto :compiled
cl /nologo /std:c++17 /EHsc /O2 /W4 examples\native\d3d12.cpp d3d12.lib dxgi.lib dxguid.lib ole32.lib windowscodecs.lib /Fo:target\release\d3d12.obj /Fe:target\release\ffgpu-d3d12.exe
goto :done
:compiled
set "headers=%~2"
if not defined headers set "headers=out\direct\affine"
cl /nologo /std:c++17 /EHsc /O2 /W4 /I"%headers%" examples\compiled\d3d12.cpp d3d12.lib dxgi.lib dxguid.lib /Fo:target\release\compiled-d3d12.obj /Fe:target\release\compiled-d3d12.exe
:done
set "result=%ERRORLEVEL%"
popd
exit /b %result%
