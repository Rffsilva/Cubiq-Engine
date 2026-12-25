//! Small sums in values: `at=0,h*0.5,w/2`, `r=mix(0.1,0.03,i/n)`.

use std::collections::HashMap;

/// What a name stands for.
#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Num(f32),
    Word(String),
    /// Places in a row, each as it is written: `x,y,z`.
    Path(Vec<String>),
}

pub type Env = HashMap<String, Val>;

struct P<'a> {
    s: &'a [u8],
    i: usize,
    env: &'a Env,
    text: &'a str,
}

const FUNCTIONS: &str = "sin cos tan asin acos atan sqrt abs floor round min max mix rnd odd pick";

impl P<'_> {
    fn peek(&self) -> u8 {
        self.s.get(self.i).copied().unwrap_or(0)
    }

    fn fail<T>(&self, why: &str) -> Result<T, String> {
        Err(format!("cannot work out '{}': {why}", self.text))
    }

    fn compare(&mut self) -> Result<f32, String> {
        let a = self.sum()?;
        let two = self.s.get(self.i + 1).copied().unwrap_or(0);
        let (op, len) = match (self.peek(), two) {
            (b'<', b'=') => (0, 2),
            (b'>', b'=') => (1, 2),
            (b'=', b'=') => (2, 2),
            (b'!', b'=') => (3, 2),
            (b'<', _) => (4, 1),
            (b'>', _) => (5, 1),
            _ => return Ok(a),
        };
        self.i += len;
        let b = self.sum()?;
        let yes = match op {
            0 => a <= b,
            1 => a >= b,
            2 => (a - b).abs() < 1e-6,
            3 => (a - b).abs() >= 1e-6,
            4 => a < b,
            _ => a > b,
        };
        Ok(yes as u8 as f32)
    }

    fn sum(&mut self) -> Result<f32, String> {
        let mut a = self.product()?;
        loop {
            match self.peek() {
                b'+' => {
                    self.i += 1;
                    a += self.product()?;
                }
                b'-' => {
                    self.i += 1;
                    a -= self.product()?;
                }
                _ => return Ok(a),
            }
        }
    }

    fn product(&mut self) -> Result<f32, String> {
        let mut a = self.power()?;
        loop {
            match self.peek() {
                b'*' => {
                    self.i += 1;
                    a *= self.power()?;
                }
                b'/' => {
                    self.i += 1;
                    let b = self.power()?;
                    if b == 0.0 {
                        return self.fail("it divides by zero");
                    }
                    a /= b;
                }
                b'%' => {
                    self.i += 1;
                    let b = self.power()?;
                    if b == 0.0 {
                        return self.fail("it divides by zero");
                    }
                    a = a.rem_euclid(b);
                }
                _ => return Ok(a),
            }
        }
    }

    fn power(&mut self) -> Result<f32, String> {
        let a = self.one()?;
        if self.peek() == b'^' {
            self.i += 1;
            return Ok(a.powf(self.power()?));
        }
        Ok(a)
    }

    fn one(&mut self) -> Result<f32, String> {
        match self.peek() {
            b'-' => {
                self.i += 1;
                Ok(-self.power()?)
            }
            b'+' => {
                self.i += 1;
                self.power()
            }
            b'(' => {
                self.i += 1;
                let v = self.compare()?;
                if self.peek() != b')' {
                    return self.fail("a ) is missing");
                }
                self.i += 1;
                Ok(v)
            }
            c if c.is_ascii_digit() || c == b'.' => {
                let a = self.i;
                while self.peek().is_ascii_digit() || self.peek() == b'.' {
                    self.i += 1;
                }
                // 1e-3
                if self.peek() == b'e' {
                    let sign = matches!(self.s.get(self.i + 1), Some(b'-' | b'+')) as usize;
                    if self.s.get(self.i + 1 + sign).is_some_and(|c| c.is_ascii_digit()) {
                        self.i += 1 + sign;
                        while self.peek().is_ascii_digit() {
                            self.i += 1;
                        }
                    }
                }
                let t = &self.text[a..self.i];
                t.parse().or_else(|_| self.fail(&format!("'{t}' is not a number")))
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let a = self.i;
                while self.peek().is_ascii_alphanumeric() || self.peek() == b'_' {
                    self.i += 1;
                }
                let name = &self.text[a..self.i];
                if self.peek() == b'(' {
                    self.i += 1;
                    let mut args = vec![self.compare()?];
                    while self.peek() == b',' {
                        self.i += 1;
                        args.push(self.compare()?);
                    }
                    if self.peek() != b')' {
                        return self.fail("a ) is missing");
                    }
                    self.i += 1;
                    return self.call(name, &args);
                }
                match self.env.get(name) {
                    Some(Val::Num(v)) => Ok(*v),
                    Some(Val::Word(w)) => self.fail(&format!("'{name}' is the word '{w}', not a number")),
                    Some(Val::Path(_)) => self.fail(&format!("'{name}' is a path, not a number")),
                    None => self.fail(&format!("nothing is called '{name}' here (set it with: let {name} = 1)")),
                }
            }
            0 => self.fail("a number is missing"),
            c => self.fail(&format!("'{}' does not belong here (no spaces inside a value)", c as char)),
        }
    }

    fn call(&self, name: &str, a: &[f32]) -> Result<f32, String> {
        let n = |k: usize| -> Result<(), String> {
            if a.len() == k {
                Ok(())
            } else {
                self.fail(&format!("{name}() takes {k} numbers"))
            }
        };
        Ok(match name {
            "sin" => (n(1)?, a[0].to_radians().sin()).1,
            "cos" => (n(1)?, a[0].to_radians().cos()).1,
            "tan" => (n(1)?, a[0].to_radians().tan()).1,
            // The way back, in degrees.
            "asin" | "acos" if a.len() == 1 && a[0].abs() > 1.0 + 1e-4 => {
                return self.fail(&format!("{name}() takes a number from -1 to 1, not {}", a[0]));
            }
            "asin" => (n(1)?, a[0].clamp(-1.0, 1.0).asin().to_degrees()).1,
            "acos" => (n(1)?, a[0].clamp(-1.0, 1.0).acos().to_degrees()).1,
            // atan(rise,run) knows all four quarters.
            "atan" if a.len() == 2 => a[0].atan2(a[1]).to_degrees(),
            "atan" if a.len() == 1 => a[0].atan().to_degrees(),
            "atan" => return self.fail("atan() takes one number, or two: atan(rise,run)"),
            // By its number, from 0 and around again, as colours are picked.
            "pick" if a.len() > 1 => a[1 + (a[0].round() as i64).rem_euclid(a.len() as i64 - 1) as usize],
            "pick" => return self.fail("pick() takes a number and a list: pick(i,0.1,0.3,0.2)"),
            "sqrt" => (n(1)?, a[0].max(0.0).sqrt()).1,
            "abs" => (n(1)?, a[0].abs()).1,
            "floor" => (n(1)?, a[0].floor()).1,
            "round" => (n(1)?, a[0].round()).1,
            "odd" => (n(1)?, a[0].round().rem_euclid(2.0)).1,
            "min" => a.iter().copied().fold(f32::MAX, f32::min),
            "max" => a.iter().copied().fold(f32::MIN, f32::max),
            "mix" => (n(3)?, a[0] + (a[1] - a[0]) * a[2]).1,
            // Different for every number, the same every time: 0 to 1.
            "rnd" => (n(1)?, crate::noise::hash1(a[0])).1,
            _ => return self.fail(&format!("there is no {name}(); there are: {FUNCTIONS}")),
        })
    }
}

pub fn number(text: &str, env: &Env) -> Result<f32, String> {
    let mut p = P {
        s: text.as_bytes(),
        i: 0,
        env,
        text,
    };
    let v = p.compare()?;
    if p.i < text.len() {
        let c = text[p.i..].chars().next().unwrap_or(' ');
        return p.fail(&format!("'{c}' does not belong here"));
    }
    if !v.is_finite() {
        return p.fail("it is not a finite number");
    }
    Ok(v)
}

/// Splits on `sep` outside brackets.
pub fn split(text: &str, sep: char) -> Vec<&str> {
    let (mut depth, mut from, mut out) = (0, 0, Vec::new());
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c == sep && depth == 0 => {
                out.push(&text[from..i]);
                from = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out
}

pub fn numbers(text: &str, env: &Env) -> Result<Vec<f32>, String> {
    split(text, ',').into_iter().map(|t| number(t, env)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_work() {
        let env: Env = [("h".to_string(), Val::Num(2.0))].into();
        assert_eq!(number("h*0.5+1", &env), Ok(2.0));
        assert_eq!(number("-(h-3)^2", &env), Ok(-1.0));
        assert_eq!(numbers("1,max(h,3),mix(0,10,0.5)", &env), Ok(vec![1.0, 3.0, 5.0]));
        assert_eq!(number("h>=2", &env), Ok(1.0));
        assert!(number("q+1", &env).unwrap_err().contains("let q"));
        assert!(number("1/0", &env).is_err());
    }
}
