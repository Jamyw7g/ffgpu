@echo off
setlocal
pushd "%~dp0.." || exit /b 1
set "bin=target\release"
set "fixtures=out\scene-fixtures"
if not exist "%fixtures%\studio\scene.dx12" goto :missing
if not exist "%bin%\scene-dx12.exe" goto :missing
if not exist "%bin%\ffgpu-d3d12.exe" goto :missing
set "scenes=ball boat clip cutout depth functions no-depth paint shaders studio tiles transparency vase wave"
if /I "%~1"=="--warp" goto :warp
"%bin%\ffgpu.exe" run examples\studio.ff --size 1280x768 --device d3d --verify --bench 21 --no-cache --depth-out out\d3d-depth.png -o out\d3d-color.png || goto :fail
"%bin%\test-scene.exe" d3d || goto :fail
if exist "%bin%\test-direct.exe" "%bin%\test-direct.exe" d3d || goto :fail
set "device="
goto :check
:warp
set "device=--warp"
:check
if exist "%bin%\compiled-d3d12.exe" (
    "%bin%\compiled-d3d12.exe" %device% > out\dx12-compiled.txt || goto :fail
    findstr /L /C:"0 0 1 5 11" out\dx12-compiled.txt >nul || goto :fail
)
if exist out\affine\program.dx12 (
    "%bin%\ffgpu-d3d12.exe" out\affine %device% --tensor x=-3,-1,0,2,5 > out\dx12-affine.json || goto :fail
    findstr /L /C:"[0,0,1,5,11]" out\dx12-affine.json >nul || goto :fail
)
if exist out\sunset-shaders\program.dx12 if exist out\lens-shaders\program.dx12 (
    "%bin%\ffgpu-d3d12.exe" out\sunset-shaders %device% -o out\dx12-sky.png || goto :fail
    "%bin%\ffgpu-d3d12.exe" out\lens-shaders %device% -i out\dx12-sky.png -o out\dx12-lens.png || goto :fail
)
if exist out\studio-shaders\expected.depth (
    "%bin%\scene-dx12.exe" %device% out\studio-shaders || goto :fail
    "%bin%\scene-dx12.exe" %device% --generic out\studio-shaders || goto :fail
)
"%bin%\ffgpu-d3d12.exe" "%fixtures%\studio" %device% -o out\dx12-standalone.png --depth-raw out\dx12-standalone.f32 || goto :fail
for %%S in (%scenes%) do (
    "%bin%\scene-dx12.exe" %device% "%fixtures%\%%S" || goto :fail
    "%bin%\scene-dx12.exe" %device% --generic "%fixtures%\%%S" || goto :fail
)
echo All 14 scenes passed with both shader variants.
popd
exit /b 0
:missing
echo Missing D3D12 test binaries or fixtures. See docs\validation.md or use the Windows x64 package.
:fail
popd
exit /b 1
