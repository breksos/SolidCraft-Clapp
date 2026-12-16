# Draws the clapp's icon and banner (assets/icon.png, assets/banner.png). Run it again after changing the drawing.
Add-Type -AssemblyName System.Drawing
$assets = Join-Path $PSScriptRoot 'assets'
[void][IO.Directory]::CreateDirectory($assets)

function New-Color([string]$hex, [int]$alpha = 255) { [Drawing.Color]::FromArgb($alpha, [Drawing.ColorTranslator]::FromHtml($hex)) }

function New-RoundRect([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $p = New-Object Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90); $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90); $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure(); , $p
}

# The isometric view of the point (x, y, z) from the front right and above: origin ($ox, $oy), $s pixels a unit.
function Get-Point([double]$x, [double]$y, [double]$z) {
    New-Object Drawing.PointF ([single]($script:ox + ($x - $y) * 0.8660254 * $script:s)), ([single]($script:oy + (($x + $y) * 0.5 - $z) * $script:s))
}

function Add-Face($g, $color, $corners) {
    $points = [Drawing.PointF[]]@($corners | ForEach-Object { Get-Point $_[0] $_[1] $_[2] })
    $brush = New-Object Drawing.SolidBrush $color
    $g.FillPolygon($brush, $points)
    $brush.Dispose()
}

# A circle of radius $r about (x, y, z), lying flat ("z") or on a face that looks along x ("x").
function Get-Circle([string]$normal, [double]$x, [double]$y, [double]$z, [double]$r) {
    [Drawing.PointF[]]@(0..71 | ForEach-Object {
            $a = $_ * [Math]::PI / 36
            if ($normal -eq 'z') { Get-Point ($x + $r * [Math]::Cos($a)) ($y + $r * [Math]::Sin($a)) $z }
            else { Get-Point $x ($y + $r * [Math]::Cos($a)) ($z + $r * [Math]::Sin($a)) }
        })
}

# A hole: its wall, and the part of the far side seen through it.
function Add-Hole($g, [string]$normal, [double]$x, [double]$y, [double]$z, [double]$r, [double]$depth) {
    $rim = New-Object Drawing.Drawing2D.GraphicsPath
    $rim.AddPolygon((Get-Circle $normal $x $y $z $r))
    $wall = New-Object Drawing.SolidBrush (New-Color '#2F6F8F')
    $g.FillPath($wall, $rim); $wall.Dispose()
    $floor = New-Object Drawing.Drawing2D.GraphicsPath
    if ($normal -eq 'z') { $floor.AddPolygon((Get-Circle 'z' $x $y ($z - $depth) $r)) }
    else { $floor.AddPolygon((Get-Circle 'x' ($x - $depth) $y $z $r)) }
    $state = $g.Save()
    $g.SetClip($rim)
    $dark = New-Object Drawing.SolidBrush (New-Color '#0B2233')
    $g.FillPath($dark, $floor); $dark.Dispose()
    $g.Restore($state); $floor.Dispose(); $rim.Dispose()
}

# A dimension: a line with arrowheads from one point to another, and its extension lines from the part.
function Add-Dimension($g, $from, $to, $fromPart, $toPart, [single]$width) {
    $amber = New-Color '#FFB02E'
    $thin = New-Object Drawing.Pen $amber, ([single]($width * 0.6))
    foreach ($pair in @(@($fromPart, $from), @($toPart, $to))) {
        $a = Get-Point $pair[0][0] $pair[0][1] $pair[0][2]; $b = Get-Point $pair[1][0] $pair[1][1] $pair[1][2]
        $g.DrawLine($thin, $a, (New-Object Drawing.PointF ($b.X + ($b.X - $a.X) * 0.18), ($b.Y + ($b.Y - $a.Y) * 0.18)))
    }
    $pen = New-Object Drawing.Pen $amber, $width
    $cap = New-Object Drawing.Drawing2D.AdjustableArrowCap 3.2, 3.2, $true
    $pen.CustomStartCap = $cap; $pen.CustomEndCap = $cap
    $g.DrawLine($pen, (Get-Point $from[0] $from[1] $from[2]), (Get-Point $to[0] $to[1] $to[2]))
    $pen.Dispose(); $thin.Dispose(); $cap.Dispose()
}

# An L bracket, 6 x 4 x 5 units, with a hole in its foot and one in its wall.
function Add-Bracket($g) {
    # The foot: top, end and side.
    Add-Face $g (New-Color '#DCF4FA') @(@(1.5, 0, 1.5), @(6, 0, 1.5), @(6, 4, 1.5), @(1.5, 4, 1.5))
    Add-Face $g (New-Color '#4FA8C4') @(@(6, 0, 0), @(6, 4, 0), @(6, 4, 1.5), @(6, 0, 1.5))
    # The side the foot and the wall share.
    Add-Face $g (New-Color '#8FD0E2') @(@(0, 4, 0), @(6, 4, 0), @(6, 4, 1.5), @(1.5, 4, 1.5), @(1.5, 4, 5), @(0, 4, 5))
    # The wall: the face over the foot and its top.
    Add-Face $g (New-Color '#4FA8C4') @(@(1.5, 0, 1.5), @(1.5, 4, 1.5), @(1.5, 4, 5), @(1.5, 0, 5))
    Add-Face $g (New-Color '#FFFFFF') @(@(0, 0, 5), @(1.5, 0, 5), @(1.5, 4, 5), @(0, 4, 5))
    Add-Hole $g 'z' 3.9 2 1.5 1.05 1.5
    Add-Hole $g 'x' 1.5 2 3.4 0.85 1.5
}

# A plate with a round boss and a bore.
function Add-Boss($g) {
    Add-Face $g (New-Color '#DCF4FA') @(@(0, 0, 1), @(4, 0, 1), @(4, 4, 1), @(0, 4, 1))
    Add-Face $g (New-Color '#4FA8C4') @(@(4, 0, 0), @(4, 4, 0), @(4, 4, 1), @(4, 0, 1))
    Add-Face $g (New-Color '#8FD0E2') @(@(0, 4, 0), @(4, 4, 0), @(4, 4, 1), @(0, 4, 1))
    $side = New-Object Drawing.SolidBrush (New-Color '#6BBCD4')
    $circle = New-Object Drawing.Drawing2D.GraphicsPath
    foreach ($i in 0..24) {
        $circle.Reset(); $circle.AddPolygon((Get-Circle 'z' 2 2 (1 + $i * 0.07) 1.4)); $g.FillPath($side, $circle)
    }
    $top = New-Object Drawing.SolidBrush (New-Color '#FFFFFF')
    $circle.Reset(); $circle.AddPolygon((Get-Circle 'z' 2 2 2.75 1.4)); $g.FillPath($top, $circle)
    $side.Dispose(); $top.Dispose(); $circle.Dispose()
    Add-Hole $g 'z' 2 2 2.75 0.75 1.75
}

function New-Canvas([int]$w, [int]$h) {
    $bmp = New-Object Drawing.Bitmap $w, $h
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'
    $bmp, $g
}

# The icon.
$bmp, $g = New-Canvas 1024 1024
$back = New-RoundRect 0 0 1024 1024 230
$fill = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.Point 0, 0), (New-Object Drawing.Point 1024, 1024), (New-Color '#1F5C7A'), (New-Color '#0B1F33')
$g.FillPath($fill, $back)
$script:s = 74.0; $script:ox = 492.0; $script:oy = 478.0
Add-Bracket $g
Add-Dimension $g @(0, 5.3, 0) @(6, 5.3, 0) @(0, 4.2, 0) @(6, 4.2, 0) 16
$g.Dispose(); $bmp.Save((Join-Path $assets 'icon.png')); $bmp.Dispose()

# The banner: quiet on the left, where the launcher writes the name.
$bmp, $g = New-Canvas 3440 512
$fill = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.Point 0, 0), (New-Object Drawing.Point 3500, 0), (New-Color '#0B1F33'), (New-Color '#1F5C7A')
$g.FillRectangle($fill, 0, 0, 3440, 512)
# The floor grid the parts stand on, fading in from the quiet side.
$script:s = 70.0; $script:ox = 2450.0; $script:oy = 200.0
$fade = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.Point 0, 0), (New-Object Drawing.Point 3440, 0), (New-Color '#8FD0E2' 0), (New-Color '#8FD0E2' 34)
$blend = New-Object Drawing.Drawing2D.ColorBlend 4
$blend.Positions = [single[]]@(0, 0.4, 0.62, 1)
$blend.Colors = [Drawing.Color[]]@((New-Color '#8FD0E2' 0), (New-Color '#8FD0E2' 0), (New-Color '#8FD0E2' 34), (New-Color '#8FD0E2' 34))
$fade.InterpolationColors = $blend
$grid = New-Object Drawing.Pen $fade, 6
foreach ($i in -12..12) {
    $k = $i * 2
    $g.DrawLine($grid, (Get-Point $k -24 0), (Get-Point $k 24 0))
    $g.DrawLine($grid, (Get-Point -24 $k 0), (Get-Point 24 $k 0))
}
$grid.Dispose(); $fade.Dispose()
$script:s = 52.0; $script:ox = 1800.0; $script:oy = 250.0
Add-Boss $g
$script:s = 40.0; $script:ox = 2420.0; $script:oy = 238.0
Add-Bracket $g
Add-Dimension $g @(0, 5.3, 0) @(6, 5.3, 0) @(0, 4.2, 0) @(6, 4.2, 0) 10
$script:s = 56.0; $script:ox = 3090.0; $script:oy = 230.0
Add-Boss $g
$g.Dispose(); $bmp.Save((Join-Path $assets 'banner.png')); $bmp.Dispose()
