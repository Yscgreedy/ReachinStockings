//! svg-mask-v1 is a closed, ASCII-only grammar, not a general XML renderer.
//! No entity expansion, CSS, resource resolution, recursion or unbounded curves.
use std::collections::BTreeMap;

pub(super) const SIDE: usize = 64;
const UNIT: i64 = 1000;
type Point = [i64; 2];

pub(super) struct Mask {
    pub original: Vec<u8>,
    pub(super) pixels: Vec<u8>,
}

impl Mask {
    pub fn sample(&self, uv: [f64; 2]) -> f32 {
        let [x, y] = uv.map(|v| ((v * SIDE as f64) as usize).min(SIDE - 1));
        self.pixels[y * SIDE + x] as f32 / 255.0
    }

    pub fn decode(original: Vec<u8>) -> Result<Self, String> {
        if original
            .iter()
            .any(|&b| !matches!(b, b'\t' | b'\r' | b'\n' | 32..=126) || b == b'&')
        {
            return Err("expected ASCII SVG without entities".into());
        }
        let mut text = std::str::from_utf8(&original)
            .map_err(|_| "invalid SVG text")?
            .trim();
        let mut root = tag(&mut text, "<svg", "")?;
        if root.remove("xmlns") != Some("http://www.w3.org/2000/svg")
            || root.remove("viewBox") != Some("0 0 64 64")
            || !matches!(
                (root.remove("width"), root.remove("height")),
                (None, None) | (Some("64"), Some("64"))
            )
        {
            return Err(
                "expected SVG namespace, viewBox=\"0 0 64 64\" and optional 64x64 size".into(),
            );
        }
        no_extra(root)?;
        let mut paths = Vec::new();
        let mut remaining = 256;
        while text != "</svg>" {
            if paths.len() == 32 {
                return Err("SVG exceeds 32 paths".into());
            }
            paths.push(Polygon::parse(
                tag(&mut text, "<path", "/")?,
                &mut remaining,
            )?);
        }
        if paths.is_empty() {
            return Err("SVG requires a filled path".into());
        }
        // Four subpixel centres, composited separately before box filtering.
        let mut pixels = Vec::with_capacity(SIDE * SIDE);
        for y in 0..SIDE as i64 {
            for x in 0..SIDE as i64 {
                let mut sum = 0;
                for [dx, dy] in [[250, 250], [750, 250], [250, 750], [750, 750]] {
                    let mut alpha = 0;
                    for path in &paths {
                        if path.contains([x * UNIT + dx, y * UNIT + dy]) {
                            alpha += ((UNIT - alpha) * path.opacity + UNIT / 2) / UNIT;
                        }
                    }
                    sum += alpha;
                }
                pixels.push(((sum * 255 + 2000) / 4000) as u8);
            }
        }
        Ok(Self { original, pixels })
    }
}

type Attributes<'a> = BTreeMap<&'a str, &'a str>;

fn no_extra(attrs: Attributes<'_>) -> Result<(), String> {
    if let Some(name) = attrs.keys().next() {
        return Err(format!("unsupported SVG attribute {name}"));
    }
    Ok(())
}

fn tag<'a>(text: &mut &'a str, start: &str, suffix: &str) -> Result<Attributes<'a>, String> {
    let rest = text
        .strip_prefix(start)
        .ok_or_else(|| format!("unsupported SVG content, expected {start}"))?;
    let (body, tail) = rest.split_once('>').ok_or("unterminated SVG tag")?;
    let mut body = body
        .strip_suffix(suffix)
        .ok_or("SVG paths must be self-closing")?;
    *text = tail.trim_start();
    let mut attrs = Attributes::new();
    while !body.is_empty() {
        let trimmed = body.trim_start();
        if trimmed.len() == body.len() {
            return Err("expected SVG attribute separator".into());
        }
        if trimmed.is_empty() {
            break;
        }
        let (name, value) = trimmed
            .split_once('=')
            .ok_or("missing SVG attribute value")?;
        let name = name.trim_end();
        if name.is_empty()
            || name.len() > 32
            || !name.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
        {
            return Err("unsupported SVG attribute name".into());
        }
        let value = value.trim_start();
        let quote = value
            .chars()
            .next()
            .filter(|ch| matches!(ch, '\'' | '"'))
            .ok_or("expected quoted SVG value")?;
        let (value, rest) = value[1..]
            .split_once(quote)
            .ok_or("unterminated SVG value")?;
        if value.contains('<') || attrs.insert(name, value).is_some() {
            return Err("invalid or duplicate SVG attribute".into());
        }
        if attrs.len() > 6 {
            return Err("too many SVG attributes".into());
        }
        body = rest;
    }
    Ok(attrs)
}

// Coordinates have at most three fractional digits. After transform each
// absolute component is <= 4,096,000 so edge cross products fit in i64.
fn number(s: &str) -> Result<i64, String> {
    let invalid = "expected SVG decimal within ±4096 (up to three fractional digits)";
    let digits = s.strip_prefix('-').unwrap_or(s);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty()
        || whole.len() > 4
        || fraction.len() > 3
        || digits.ends_with('.')
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return Err(invalid.into());
    }
    let mut value = whole.parse::<i64>().map_err(|_| invalid)? * UNIT;
    for (digit, weight) in fraction.bytes().zip([100, 10, 1]) {
        value += (digit - b'0') as i64 * weight;
    }
    if value > 4096 * UNIT {
        return Err(invalid.into());
    }
    Ok(if s.starts_with('-') { -value } else { value })
}

fn transform(value: Option<&str>) -> Result<(Point, Point), String> {
    let Some(s) = value else {
        return Ok(([1, 1], [0, 0]));
    };
    let invalid = "expected SVG translate(x y) or nonzero integer scale(x y) within ±16";
    let (kind, args) = s
        .strip_suffix(')')
        .and_then(|s| s.split_once('('))
        .ok_or(invalid)?;
    let mut args = args.split_ascii_whitespace();
    let pair = [
        number(args.next().ok_or(invalid)?)?,
        number(args.next().ok_or(invalid)?)?,
    ];
    if args.next().is_some() {
        return Err(invalid.into());
    }
    match kind {
        "translate" => Ok(([1, 1], pair)),
        "scale"
            if pair
                .iter()
                .all(|&x| x != 0 && x % UNIT == 0 && x.abs() <= 16 * UNIT) =>
        {
            Ok((pair.map(|x| x / UNIT), [0, 0]))
        }
        _ => Err(invalid.into()),
    }
}

struct Polygon {
    points: Vec<Point>,
    opacity: i64,
    evenodd: bool,
}

impl Polygon {
    fn parse(mut attrs: Attributes<'_>, remaining: &mut usize) -> Result<Self, String> {
        let fill = attrs.remove("fill").ok_or("missing SVG fill")?;
        if fill.len() != 7
            || !fill.starts_with('#')
            || !fill[1..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("expected solid SVG fill #RRGGBB".into());
        }
        let opacity = number(attrs.remove("fill-opacity").unwrap_or("1"))?;
        if !(0..=UNIT).contains(&opacity) {
            return Err("SVG fill-opacity outside [0,1]".into());
        }
        let evenodd = match attrs.remove("fill-rule").unwrap_or("nonzero") {
            "nonzero" => false,
            "evenodd" => true,
            _ => return Err("unsupported SVG fill-rule".into()),
        };
        let (scale, offset) = transform(attrs.remove("transform"))?;
        let mut d = attrs.remove("d").ok_or("missing SVG path d")?.trim();
        no_extra(attrs)?;
        let mut points = Vec::new();
        let mut point = [0, 0];
        loop {
            let cmd = *d.as_bytes().first().ok_or("SVG path must end with Z")?;
            d = d[1..].trim_start();
            if cmd == b'Z' && d.is_empty() && points.len() >= 3 {
                break;
            }
            let axes: &[usize] = match (cmd, points.is_empty()) {
                (b'M', true) | (b'L', false) => &[0, 1],
                (b'H', false) => &[0],
                (b'V', false) => &[1],
                _ => {
                    return Err(
                        "expected closed SVG polygon with explicit absolute M L H V Z commands"
                            .into(),
                    );
                }
            };
            *remaining = remaining.checked_sub(1).ok_or("SVG exceeds 256 vertices")?;
            for &axis in axes {
                let n = d
                    .find(|ch: char| ch.is_ascii_whitespace() || ch.is_ascii_alphabetic())
                    .unwrap_or(d.len());
                let x = number(&d[..n])? * scale[axis] + offset[axis];
                if x.abs() > 4096 * UNIT {
                    return Err("SVG transformed coordinate exceeds ±4096".into());
                }
                point[axis] = x;
                d = d[n..].trim_start();
            }
            points.push(point);
        }
        Ok(Self {
            points,
            opacity,
            evenodd,
        })
    }

    fn contains(&self, [x, y]: Point) -> bool {
        // Half-open crossings: a shared vertex contributes once.
        let mut winding: i32 = 0;
        let [mut ax, mut ay] = self.points[self.points.len() - 1];
        for &[bx, by] in &self.points {
            if (ay > y) != (by > y) {
                let cross = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
                if by > ay && cross > 0 {
                    winding += 1;
                }
                if ay > by && cross < 0 {
                    winding -= 1;
                }
            }
            ax = bx;
            ay = by;
        }
        if self.evenodd {
            winding % 2 != 0
        } else {
            winding != 0
        }
    }
}
