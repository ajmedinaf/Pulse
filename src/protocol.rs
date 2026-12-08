pub struct Framer {
    line: Vec<u8>,
    event: Vec<u8>,
    sse: bool,
    saw_data: bool,
    skip_lf: bool,
    limit: usize,
}

impl Framer {
    pub fn new(sse: bool, frame_limit: usize) -> Self {
        Self {
            line: Vec::new(),
            event: Vec::new(),
            sse,
            saw_data: false,
            skip_lf: false,
            limit: frame_limit,
        }
    }

    pub fn push(&mut self, bytes: &[u8], mut emit: impl FnMut(&[u8])) -> Result<(), &'static str> {
        for &b in bytes {
            if std::mem::take(&mut self.skip_lf) && b == b'\n' {
                continue;
            }
            if b == b'\n' || (self.sse && b == b'\r') {
                self.skip_lf = b == b'\r';
                self.line(&mut emit)?;
            } else {
                if self.line.len() >= self.limit {
                    return Err("line limit");
                }
                self.line.push(b);
            }
        }
        Ok(())
    }

    pub fn finish(&mut self, mut emit: impl FnMut(&[u8])) -> Result<(), &'static str> {
        if !self.sse && !self.line.is_empty() {
            self.line(&mut emit)?;
        }
        Ok(())
    }

    fn line(&mut self, emit: &mut impl FnMut(&[u8])) -> Result<(), &'static str> {
        let line = self.line.strip_suffix(b"\r").unwrap_or(&self.line);
        if !self.sse {
            if !line.iter().all(u8::is_ascii_whitespace) {
                emit(line);
            }
        } else if line.is_empty() {
            if self.saw_data {
                emit(&self.event);
            }
            self.event.clear();
            self.saw_data = false;
        } else if line == b"data" || line.starts_with(b"data:") {
            let field = line.strip_prefix(b"data:").unwrap_or_default();
            let field = field.strip_prefix(b" ").unwrap_or(field);
            if self.event.len() + field.len() + usize::from(self.saw_data) > self.limit {
                return Err("event limit");
            }
            if self.saw_data {
                self.event.push(b'\n');
            }
            self.saw_data = true;
            self.event.extend_from_slice(field);
        }
        self.line.clear();
        Ok(())
    }
}
