<#
.SYNOPSIS
  Build AK820 Agent's Windows icon from the Mac icon's bunny.

.DESCRIPTION
  The Jackrabbit bunny (ak820-agent/macos-app/icons/bunny-white.svg, Icon
  Composer's layer, a full 1024 artboard) on a dark rounded tile in the Mac
  icon's colours: a gradient from #2f3339 at the top to #202327 at the bottom
  (sampled from Icon Composer's render of AppIcon.icon), corners at 20% of the
  tile (JD's option B, 12-07, plans/WINDOWS-INSTALLER-PLAN.md), and a faint
  light rim so the tile still reads on a dark taskbar. At 32 px and below the
  bunny is drawn larger (1.22x, 1.45x at 16 px) so its ears survive.

  Writes ak820-agent/packaging/windows/AK820Agent.ico (16, 20, 24, 32, 40, 48,
  64 and 256 px) and AK820Agent-256.png beside it. Commit the outputs with any
  change here: a release build uses them and needs no ImageMagick.

  Needs ImageMagick 7 (`magick`) with its librsvg SVG delegate.

.EXAMPLE
  pwsh scripts/build-windows-icons.ps1
#>
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'

$Root = Split-Path -Parent $PSScriptRoot
$Svg = Join-Path $Root 'ak820-agent/macos-app/icons/bunny-white.svg'
$Out = Join-Path $Root 'ak820-agent/packaging/windows'
$Top = '#2f3339'; $Bottom = '#202327'
$Inset = 24          # px of 1024 left transparent around the tile
$Radius = 195        # the tile's corner radius: 20% of its 976 px

if (-not (Get-Command magick -ErrorAction SilentlyContinue)) { throw 'ImageMagick 7 (magick) is not on PATH' }
if (-not (Test-Path $Svg)) { throw "missing $Svg" }
New-Item -ItemType Directory -Force $Out | Out-Null
$Tmp = Join-Path ([IO.Path]::GetTempPath()) ("ak820-icons-" + [guid]::NewGuid())
New-Item -ItemType Directory $Tmp | Out-Null

function Invoke-Magick {
    & magick @args
    if ($LASTEXITCODE -ne 0) { throw "magick failed ($LASTEXITCODE): $args" }
}

try {
    $Tile = 1024 - 2 * $Inset
    $Bunny = Join-Path $Tmp 'bunny.png'
    Invoke-Magick -background none -density 96 $Svg -resize 1024x1024 $Bunny

    # The tile: the gradient, cut to the rounded square, then the rim inside its edge.
    $Mask = Join-Path $Tmp 'mask.png'; $Rim = Join-Path $Tmp 'rim.png'; $Plate = Join-Path $Tmp 'plate.png'
    Invoke-Magick -size "${Tile}x${Tile}" xc:black -fill white -draw "roundrectangle 0,0 $($Tile-1),$($Tile-1) $Radius,$Radius" $Mask
    Invoke-Magick -size "${Tile}x${Tile}" "gradient:$Top-$Bottom" -colorspace sRGB -type TrueColor $Mask `
        -alpha off -compose CopyOpacity -composite `
        -compose over -background none -gravity center -extent 1024x1024 "PNG32:$Plate"
    Invoke-Magick -size "${Tile}x${Tile}" xc:none -fill none -stroke 'rgba(255,255,255,0.14)' -strokewidth 14 `
        -draw "roundrectangle 7,7 $($Tile-8),$($Tile-8) $($Radius-7),$($Radius-7)" `
        -background none -gravity center -extent 1024x1024 "PNG32:$Rim"
    Invoke-Magick $Plate $Rim -compose over -composite "PNG32:$Plate"

    # One 1024 master per bunny scale.
    $Masters = @{}
    foreach ($k in 1.00, 1.22, 1.45) {
        $s = [int][math]::Floor($Tile * $k)
        $b = Join-Path $Tmp "bunny-$k.png"; $m = Join-Path $Tmp "master-$k.png"
        Invoke-Magick $Bunny -resize "${s}x${s}" $b
        Invoke-Magick $Plate $b -gravity center -compose over -composite "PNG32:$m"
        $Masters[$k] = $m
    }

    $Sizes = [ordered]@{ 16 = 1.45; 20 = 1.22; 24 = 1.22; 32 = 1.22; 40 = 1.00; 48 = 1.00; 64 = 1.00; 256 = 1.00 }
    # Entries, not $Sizes[$px]: an ordered dictionary indexed by an int is positional.
    $Frames = foreach ($e in $Sizes.GetEnumerator()) {
        $px = $e.Key
        $f = Join-Path $Tmp "icon-$px.png"
        Invoke-Magick $Masters[$e.Value] -filter Lanczos -resize "${px}x${px}" "PNG32:$f"
        $f
    }
    Invoke-Magick @Frames (Join-Path $Out 'AK820Agent.ico')
    Copy-Item (Join-Path $Tmp 'icon-256.png') (Join-Path $Out 'AK820Agent-256.png') -Force

    $ico = Get-Item (Join-Path $Out 'AK820Agent.ico')
    Write-Host ("wrote {0} ({1:N0} bytes, {2} sizes) and AK820Agent-256.png" -f $ico.FullName, $ico.Length, $Sizes.Count)
}
finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}
