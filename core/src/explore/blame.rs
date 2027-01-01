use super::*;
use std::collections::HashMap;

#[derive(Debug)]
pub struct Attribution {
    /// One-based line number in the selected snapshot.
    pub first: usize,
    pub count: usize,
    pub id: String,
    pub path: PathBuf,
    pub author: String,
    pub summary: String,
    /// History stopped here. The commit may have inherited these lines.
    pub shallow: bool,
}

impl Repository {
    /// Incremental blame emits one record per contiguous run, not a copy
    /// of the author metadata for every line. Runs arrive out of order.
    pub fn file_blame(&self, id: &str, file: &Path) -> Result<(String, Vec<Attribution>)> {
        let text = self.commit_text(id, file)?;
        if text.is_empty() {
            return Ok((text, vec![]));
        }
        let bytes = run(git(&self.root)
            .args([
                "-c",
                "blame.showRoot=false",
                "blame",
                "--incremental",
                "--no-textconv",
                "--encoding=UTF-8",
                id,
                "--",
            ])
            .arg(file))?;
        let mut lines = bytes.split(|&b| b == b'\n').filter(|s| !s.is_empty());
        let mut authors = HashMap::<String, (String, String, bool)>::new();
        let mut runs = Vec::new();
        while let Some(header) = lines.next() {
            let mut fields = header.split(|&b| b == b' ');
            let id = object_id(fields.next().ok_or_else(malformed)?)?;
            let mut number = || {
                display(fields.next().ok_or_else(malformed)?)
                    .parse::<usize>()
                    .map_err(Error::other)
            };
            let _original = number()?;
            let first = number()?;
            let count = number()?;
            let (author, summary, shallow) = authors.entry(id.clone()).or_default();
            let path = loop {
                let line = lines.next().ok_or_else(malformed)?;
                if let Some(raw) = line.strip_prefix(b"filename ") {
                    break filename(raw)?;
                } else if let Some(name) = line.strip_prefix(b"author ") {
                    *author = display(name);
                } else if let Some(subject) = line.strip_prefix(b"summary ") {
                    *summary = display(subject);
                } else if line == b"boundary" {
                    // Incremental blame emits metadata once per commit, even
                    // for disjoint runs. A genuine root is also a boundary.
                    *shallow = crate::changes::root_blocker(&self.root, &id, run)?.is_some();
                }
            };
            runs.push(Attribution {
                first,
                count,
                id,
                path,
                author: author.clone(),
                summary: summary.clone(),
                shallow: *shallow,
            });
        }
        runs.sort_by_key(|r| r.first);
        let mut next = 1;
        for run in &runs {
            if run.first != next || run.count == 0 {
                return Err(malformed());
            }
            next = next.checked_add(run.count).ok_or_else(malformed)?;
        }
        if next != text.lines().count() + 1 {
            return Err(malformed());
        }
        Ok((text, runs))
    }
}

// Blame has no -z mode. Git C-quotes paths with control or non-ASCII
// bytes, including names from before a rename.
fn filename(raw: &[u8]) -> Result<PathBuf> {
    let Some(quoted) = raw.strip_prefix(b"\"") else {
        return path(raw);
    };
    let mut bytes = quoted
        .strip_suffix(b"\"")
        .ok_or_else(malformed)?
        .iter()
        .copied();
    let mut result = Vec::new();
    while let Some(first) = bytes.next() {
        let value = if first != b'\\' {
            first
        } else {
            match bytes.next().ok_or_else(malformed)? {
                b'a' => 7,
                b'b' => 8,
                b't' => 9,
                b'n' => 10,
                b'v' => 11,
                b'f' => 12,
                b'r' => 13,
                x @ (b'"' | b'\\') => x,
                digit @ b'0'..=b'3' => {
                    let mut octal = || {
                        bytes
                            .next()
                            .filter(|n| (b'0'..=b'7').contains(n))
                            .map(|n| n - b'0')
                            .ok_or_else(malformed)
                    };
                    (digit - b'0') * 64 + octal()? * 8 + octal()?
                }
                _ => return Err(malformed()),
            }
        };
        result.push(value);
    }
    path(&result)
}
