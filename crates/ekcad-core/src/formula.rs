//! Numbers written as formulas, such as `wall * 2 + 1/8`. Lengths are in
//! millimetres and angles in degrees; `in` and `cm` after a number convert it.

/// A list of names and the formulas behind them.
pub type Names = Vec<(String, String)>;

/// Works out a formula. Names may refer to other names, but not in a circle.
pub fn evaluate(text: &str, names: &[(String, String)]) -> Result<f64, String> {
    let v = Reader { text: text.as_bytes(), at: 0, names, depth: 0 }.whole()?;
    if v.is_finite() { Ok(v) } else { Err(format!("\"{text}\" has no result.")) }
}

pub fn check_name(name: &str) -> Result<(), String> {
    let mut c = name.chars();
    let ok = c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return Err("A name starts with a letter and has only letters, digits and _.".into());
    }
    let dimension = name.strip_prefix('d').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if dimension || UNITS.iter().any(|u| u.0 == name) || FUNCTIONS.contains(&name) || name == "pi" {
        return Err(format!("{name} already has a meaning. Choose another name."));
    }
    Ok(())
}

/// Replaces a name wherever it is used.
pub fn rename(text: &str, old: &str, new: &str) -> String {
    let mut out = String::new();
    let mut word = String::new();
    for c in text.chars().chain([' ']) {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            out.push_str(if word == old { new } else { &word });
            word.clear();
            out.push(c);
        }
    }
    out.pop();
    out
}

const UNITS: [(&str, f64); 4] = [("mm", 1.0), ("cm", 10.0), ("in", 25.4), ("deg", 1.0)];
const FUNCTIONS: [&str; 10] = ["sin", "cos", "tan", "sqrt", "abs", "round", "floor", "ceil", "min", "max"];

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
    names: &'a [(String, String)],
    depth: usize,
}

impl Reader<'_> {
    fn whole(mut self) -> Result<f64, String> {
        let v = self.sum()?;
        match self.peek() {
            None => Ok(v),
            Some(c) => Err(format!("\"{}\" was not expected here.", c as char)),
        }
    }
    fn peek(&mut self) -> Option<u8> {
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
        self.text.get(self.at).copied()
    }
    fn take(&mut self, c: u8) -> bool {
        let yes = self.peek() == Some(c);
        self.at += yes as usize;
        yes
    }
    fn sum(&mut self) -> Result<f64, String> {
        let mut v = self.product()?;
        loop {
            if self.take(b'+') {
                v += self.product()?;
            } else if self.take(b'-') {
                v -= self.product()?;
            } else {
                return Ok(v);
            }
        }
    }
    fn product(&mut self) -> Result<f64, String> {
        let mut v = self.signed()?;
        loop {
            if self.take(b'*') {
                v *= self.signed()?;
            } else if self.take(b'/') {
                let by = self.signed()?;
                if by == 0.0 {
                    return Err("This divides by zero.".into());
                }
                v /= by;
            } else {
                return Ok(v);
            }
        }
    }
    fn signed(&mut self) -> Result<f64, String> {
        if self.take(b'-') {
            return Ok(-self.signed()?);
        }
        self.take(b'+');
        let v = self.single()?;
        if self.take(b'^') { Ok(v.powf(self.signed()?)) } else { Ok(v) }
    }
    fn word(&mut self) -> String {
        self.peek();
        let from = self.at;
        while self.text.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.text[from..self.at]).into_owned()
    }
    fn single(&mut self) -> Result<f64, String> {
        // Brackets can nest as deep as the text is long, so limit that too.
        self.depth += 1;
        if self.depth > 100 {
            return Err("This formula is too long, or refers to itself.".into());
        }
        let v = self.item();
        self.depth -= 1;
        v
    }
    fn item(&mut self) -> Result<f64, String> {
        let Some(c) = self.peek() else { return Err("Type a number or a formula.".into()) };
        if self.take(b'(') {
            let v = self.sum()?;
            return if self.take(b')') { Ok(v) } else { Err("A closing bracket is missing.".into()) };
        }
        if c.is_ascii_digit() || c == b'.' {
            let from = self.at;
            while self.text.get(self.at).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
                self.at += 1;
            }
            let digits = std::str::from_utf8(&self.text[from..self.at]).unwrap();
            let v: f64 = digits.parse().map_err(|_| format!("\"{digits}\" is not a number."))?;
            if self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                let unit = self.word();
                let by = UNITS.iter().find(|u| u.0 == unit).ok_or_else(|| format!("\"{unit}\" is not a unit. Use mm, cm, in or deg."))?;
                return Ok(v * by.1);
            }
            return Ok(v);
        }
        let word = self.word();
        if word.is_empty() {
            let c = String::from_utf8_lossy(&self.text[self.at..]).chars().next().unwrap_or(' ');
            return Err(format!("\"{c}\" was not expected here."));
        }
        if self.take(b'(') {
            let mut list = vec![self.sum()?];
            while self.take(b',') {
                list.push(self.sum()?);
            }
            if !self.take(b')') {
                return Err("A closing bracket is missing.".into());
            }
            let a = list[0];
            return Ok(match word.as_str() {
                "sin" => a.to_radians().sin(),
                "cos" => a.to_radians().cos(),
                "tan" => a.to_radians().tan(),
                "sqrt" => a.sqrt(),
                "abs" => a.abs(),
                "round" => a.round(),
                "floor" => a.floor(),
                "ceil" => a.ceil(),
                "min" => list.into_iter().fold(f64::MAX, f64::min),
                "max" => list.into_iter().fold(f64::MIN, f64::max),
                _ => return Err(format!("There is no function called {word}.")),
            });
        }
        if word == "pi" {
            return Ok(std::f64::consts::PI);
        }
        let Some((_, text)) = self.names.iter().find(|n| n.0 == word) else {
            return Err(format!("Nothing is called {word}."));
        };
        Reader { text: text.as_bytes(), at: 0, names: self.names, depth: self.depth + 5 }.whole()
    }
}
