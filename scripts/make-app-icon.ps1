# Generates the Folder Organizer app icon: a teal rounded tile with a white
# folder and an amber tab. Writes PNG sizes and a multi-entry icon.ico that
# tauri-build embeds as the Windows resource.
#
# Usage: powershell -ExecutionPolicy Bypass -File scripts/make-app-icon.ps1

Add-Type -AssemblyName System.Drawing

$root = Split-Path -Parent $PSScriptRoot
$iconsDir = Join-Path $root "crates/organizer-desktop/icons"
New-Item -ItemType Directory -Force -Path $iconsDir | Out-Null

function New-IconBitmap([int]$size) {
    $bmp = New-Object System.Drawing.Bitmap($size, $size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)

    $scale = $size / 256.0
    $g.ScaleTransform($scale, $scale)

    # Rounded tile background.
    $tile = New-Object System.Drawing.Drawing2D.GraphicsPath
    $r = 56.0
    $x = 14.0
    $y = 14.0
    $w = 228.0
    $d = $r * 2
    $tile.AddArc($x, $y, $d, $d, 180, 90)
    $tile.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $tile.AddArc($x + $w - $d, $y + $w - $d, $d, $d, 0, 90)
    $tile.AddArc($x, $y + $w - $d, $d, $d, 90, 90)
    $tile.CloseFigure()

    $teal = New-Object System.Drawing.SolidBrush([System.Drawing.ColorTranslator]::FromHtml("#0D9488"))
    $g.FillPath($teal, $tile)

    # Folder tab.
    $amber = New-Object System.Drawing.SolidBrush([System.Drawing.ColorTranslator]::FromHtml("#F59E0B"))
    $tab = New-Object System.Drawing.Drawing2D.GraphicsPath
    $tab.AddPolygon(@(
        (New-Object System.Drawing.PointF(74, 84)),
        (New-Object System.Drawing.PointF(126, 84)),
        (New-Object System.Drawing.PointF(140, 104)),
        (New-Object System.Drawing.PointF(74, 104))
    ))
    $g.FillPath($amber, $tab)

    # Folder body.
    $body = New-Object System.Drawing.Drawing2D.GraphicsPath
    $bx = 62.0
    $by = 100.0
    $bw = 132.0
    $bh = 92.0
    $br = 16.0
    $bd = $br * 2
    $body.AddArc($bx, $by, $bd, $bd, 180, 90)
    $body.AddArc($bx + $bw - $bd, $by, $bd, $bd, 270, 90)
    $body.AddArc($bx + $bw - $bd, $by + $bh - $bd, $bd, $bd, 0, 90)
    $body.AddArc($bx, $by + $bh - $bd, $bd, $bd, 90, 90)
    $body.CloseFigure()
    $white = New-Object System.Drawing.SolidBrush([System.Drawing.Color]::White)
    $g.FillPath($white, $body)

    # Paper sheet peeking out of the folder.
    $sheetTop = New-Object System.Drawing.SolidBrush([System.Drawing.ColorTranslator]::FromHtml("#E2E8F0"))
    $g.FillRectangle($sheetTop, 92, 88, 72, 24)

    $teal.Dispose(); $amber.Dispose(); $white.Dispose(); $sheetTop.Dispose()
    $tile.Dispose(); $tab.Dispose(); $body.Dispose()
    $g.Dispose()
    return $bmp
}

$sizes = @(256, 64, 48, 32, 16)
$pngs = @()
foreach ($s in $sizes) {
    $bmp = New-IconBitmap $s
    $path = Join-Path $iconsDir ("icon-{0}.png" -f $s)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $pngs += ,@{ Size = $s; Bytes = [System.IO.File]::ReadAllBytes($path) }
    $bmp.Dispose()
}

# icon.ico with one PNG-compressed entry per size (Vista and newer).
$ms = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter($ms)
$bw.Write([UInt16]0)
$bw.Write([UInt16]1)
$bw.Write([UInt16]$pngs.Count)
$offset = 6 + (16 * $pngs.Count)
foreach ($p in $pngs) {
    $dim = if ($p.Size -ge 256) { 0 } else { $p.Size }
    $bw.Write([Byte]$dim)
    $bw.Write([Byte]$dim)
    $bw.Write([Byte]0)
    $bw.Write([Byte]0)
    $bw.Write([UInt16]1)
    $bw.Write([UInt16]32)
    $bw.Write([UInt32]$p.Bytes.Length)
    $bw.Write([UInt32]$offset)
    $offset += $p.Bytes.Length
}
foreach ($p in $pngs) {
    $bw.Write($p.Bytes)
}
$bw.Flush()
[System.IO.File]::WriteAllBytes((Join-Path $iconsDir "icon.ico"), $ms.ToArray())
$bw.Dispose(); $ms.Dispose()

Write-Output ("icon.ico written with sizes: " + ($sizes -join ", "))
