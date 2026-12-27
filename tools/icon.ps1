$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
$path = Join-Path $PSScriptRoot "../src-tauri/icons"
[IO.Directory]::CreateDirectory($path) | Out-Null
$bmp = [Drawing.Bitmap]::new(128,128)
$g = [Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.Clear([Drawing.Color]::FromArgb(15,15,17))
$pen = [Drawing.Pen]::new([Drawing.Color]::White,13)
$g.DrawLines($pen,[Drawing.Point[]]@([Drawing.Point]::new(30,100),[Drawing.Point]::new(30,28),[Drawing.Point]::new(98,100),[Drawing.Point]::new(98,28)))
$g.FillEllipse([Drawing.Brushes]::White,57,57,14,14)
$bmp.Save((Join-Path $path 'icon.png'),[Drawing.Imaging.ImageFormat]::Png)
$ico = [Drawing.Icon]::FromHandle($bmp.GetHicon())
$f=[IO.File]::Create((Join-Path $path 'icon.ico'))
try { $ico.Save($f) } finally { $f.Dispose(); $ico.Dispose(); $g.Dispose(); $bmp.Dispose() }
