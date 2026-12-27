# Draws the OpenRustau icon and logotype into this folder.
Add-Type -AssemblyName System.Drawing
$orange = '#F74C00'; $light = '#FF9A5C'; $dark = '#2B2220'

function New-Canvas($w, $h) {
    $b = New-Object Drawing.Bitmap $w, $h
    $g = [Drawing.Graphics]::FromImage($b)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'
    $g.TextRenderingHint = 'AntiAlias'
    $b, $g
}
function Get-Brush($c) { New-Object Drawing.SolidBrush ([Drawing.ColorTranslator]::FromHtml($c)) }
function Get-Points([double[]]$v) {
    $p = for ($i = 0; $i -lt $v.Count; $i += 2) { New-Object Drawing.PointF $v[$i], $v[$i + 1] }
    , [Drawing.PointF[]]$p
}

# The icon on a 240 x 240 grid, after OpenUtau's: a note made of an "o" and a "u".
function New-Icon([int]$size) {
    $b, $g = New-Canvas $size $size
    $g.ScaleTransform($size / 240, $size / 240)
    $clip = New-Object Drawing.Drawing2D.GraphicsPath
    foreach ($a in @(0, 0, 180), @(192, 0, 270), @(192, 192, 0), @(0, 192, 90)) { $clip.AddArc($a[0], $a[1], 48, 48, $a[2], 90) }
    $clip.CloseFigure()
    $g.FillPath((Get-Brush $dark), $clip)
    $g.SetClip($clip)
    $g.FillPolygon((Get-Brush $orange), (Get-Points 0, 0, 240, 0, 240, 44, 0, 95))
    $g.FillPolygon((Get-Brush $light), (Get-Points 0, 197, 240, 146, 240, 240, 0, 240))
    $g.FillPolygon((Get-Brush $orange), (Get-Points 100, 168, 123, 168, 154, 40, 132, 40))
    # u
    $pen = New-Object Drawing.Pen ([Drawing.Color]::White), 23
    $g.DrawLine($pen, 143.5, 40, 143.5, 61)
    $g.DrawArc($pen, 143.5, 38, 45, 45, 180, -180)
    $g.DrawLine($pen, 188.5, 52, 188.5, 61)
    # o, as a gear
    $path = New-Object Drawing.Drawing2D.GraphicsPath
    $n = 10; $points = @()
    for ($i = 0; $i -lt $n; $i++) {
        foreach ($t in @(-0.29, 39), @(-0.19, 49), @(0.19, 49), @(0.29, 39)) {
            $a = 2 * [Math]::PI * ($i + $t[0]) / $n
            $points += 82 + $t[1] * [Math]::Cos($a); $points += 158 + $t[1] * [Math]::Sin($a)
        }
    }
    $path.AddPolygon((Get-Points $points))
    $g.FillPath([Drawing.Brushes]::White, $path)
    $g.FillEllipse((Get-Brush $dark), 62, 138, 40, 40)
    $g.Dispose()
    $b
}

# "OPENRUSTAU", with RUST in orange. Same size as OpenUtau's logotype.
function New-Logotype([string]$color) {
    $w = 560; $h = 48; $s = 4
    $b, $g = New-Canvas ($w * $s) ($h * $s)
    $family = New-Object Drawing.FontFamily 'Bahnschrift'
    $format = [Drawing.StringFormat]::GenericTypographic
    $x = 0.0; $parts = @()
    foreach ($c in 'OPENRUSTAU'.ToCharArray()) {
        $p = New-Object Drawing.Drawing2D.GraphicsPath
        $p.FillMode = 'Winding'
        $p.AddString([string]$c, $family, 1, 100, (New-Object Drawing.PointF 0, 0), $format)
        $r = $p.GetBounds()
        $m = New-Object Drawing.Drawing2D.Matrix
        $m.Translate($x - $r.X, 0); $p.Transform($m)
        $x += $r.Width + 24; $parts += $p
    }
    $box = $parts[0].GetBounds(); $scale = [Math]::Min(46 / $box.Height, 552 / ($x - 24))
    $g.ScaleTransform($s, $s)
    $g.TranslateTransform(($w - ($x - 24) * $scale) / 2, ($h - $box.Height * $scale) / 2)
    $g.ScaleTransform($scale, $scale); $g.TranslateTransform(0, -$box.Y)
    for ($i = 0; $i -lt $parts.Count; $i++) {
        $g.FillPath((Get-Brush $(if ($i -ge 4 -and $i -le 7) { $orange } else { $color })), $parts[$i])
    }
    $g.Dispose()
    $out, $g = New-Canvas $w $h
    $g.InterpolationMode = 'HighQualityBicubic'; $g.DrawImage($b, 0, 0, $w, $h); $g.Dispose()
    $out
}

function Save-Ico([string]$file, [int[]]$sizes) {
    $images = foreach ($n in $sizes) {
        $m = New-Object IO.MemoryStream; (New-Icon $n).Save($m, [Drawing.Imaging.ImageFormat]::Png); , $m.ToArray()
    }
    $w = New-Object IO.BinaryWriter ([IO.File]::Create($file))
    $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $n = [byte]($sizes[$i] % 256)
        $w.Write($n); $w.Write($n); $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]32)
        $w.Write([uint32]$images[$i].Length); $w.Write([uint32]$offset); $offset += $images[$i].Length
    }
    foreach ($d in $images) { $w.Write([byte[]]$d) }
    $w.Close()
}

(New-Icon 256).Save("$PSScriptRoot\OpenRustau.png")
Save-Ico "$PSScriptRoot\OpenRustau.ico" 16, 24, 32, 48, 64, 128, 256
(New-Logotype '#333333').Save("$PSScriptRoot\logotype.png")
(New-Logotype '#FFFFFF').Save("$PSScriptRoot\logotype-w.png")

# Preview: icon and name as on the splash screen, plus the small sizes.
$b, $g = New-Canvas 800 360
$g.Clear([Drawing.ColorTranslator]::FromHtml('#26232C'))
$g.DrawImage((New-Icon 192), 304, 30, 192, 192)
$g.DrawImage([Drawing.Image]::FromFile("$PSScriptRoot\logotype-w.png"), 160, 255, 480, 41)
$x = 650; foreach ($n in 48, 32, 16) { $g.DrawImage((New-Icon $n), $x, 40, $n, $n); $x += $n + 10 }
$g.Dispose(); $b.Save("$PSScriptRoot\preview.png")
