use eframe::egui::Context;
use luxogit_core::{
    Commit, History, Repository,
    graph::{Layout, Row},
};
use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
};

use crate::inspector::Inspector;

const PAGE_SIZE: usize = 256;

/// Replacing a job drops its receiver. A late result can only reach the
/// repository, selection or file that requested it.
pub struct Job<T>(mpsc::Receiver<io::Result<T>>);

impl<T: Send + 'static> Job<T> {
    pub fn spawn(ctx: &Context, read: impl FnOnce() -> io::Result<T> + Send + 'static) -> Self {
        let ctx = ctx.clone();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            if sender.send(read()).is_ok() {
                ctx.request_repaint();
            }
        });
        Self(receiver)
    }

    pub fn poll(&self) -> Option<io::Result<T>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(io::Error::other("Reader stopped."))),
        }
    }
}

struct Reader {
    history: History,
    layout: Layout,
}

pub struct Entry {
    pub commit: Commit,
    pub timestamp: Option<chrono::DateTime<chrono::FixedOffset>>,
    pub row: Row,
}

struct Page {
    entries: Vec<Entry>,
    more: Option<Reader>,
}

enum Jump {
    Tip { inspect: bool },
    Restore { selected: bool, rows_above: f32 },
}

impl Reader {
    fn page(mut self) -> io::Result<Page> {
        let commits = self.history.next_page(PAGE_SIZE)?;
        let more = commits.len() == PAGE_SIZE;
        let entries = commits
            .into_iter()
            .map(|commit| {
                let row = self.layout.push(&commit.id, &commit.parents);
                let timestamp = chrono::DateTime::parse_from_rfc3339(&commit.committed).ok();
                Entry {
                    commit,
                    timestamp,
                    row,
                }
            })
            .collect();
        Ok(Page {
            entries,
            more: more.then_some(self),
        })
    }
}

pub struct Session {
    pub repo: Arc<Repository>,
    pub entries: Vec<Entry>,
    pub tips: HashMap<String, Vec<usize>>,
    pub lane_count: usize,
    pub selected: Option<usize>,
    pub inspector: Option<Inspector>,
    pub scroll_to: Option<usize>,
    /// Fractional row at the top of the viewport, independent of pixel height.
    pub top: f32,
    pub warning: Option<String>,
    reader: Option<Reader>,
    loading: Option<Job<Page>>,
    seeking: Option<(String, Jump)>,
}

impl Session {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let repo = Repository::open(&path)?;
        let reader = Reader {
            history: repo.history()?,
            layout: Layout::with_head(repo.head.clone()),
        };
        let mut tips = HashMap::<_, Vec<usize>>::new();
        for (i, r) in repo.refs.iter().enumerate() {
            tips.entry(r.tip.clone()).or_default().push(i);
        }
        let mut session = Self {
            repo: Arc::new(repo),
            tips,
            entries: vec![],
            selected: None,
            lane_count: 1,
            inspector: None,
            reader: None,
            loading: None,
            seeking: None,
            scroll_to: Some(0),
            top: 0.0,
            warning: None,
        };
        session.append(reader.page()?);
        Ok(session)
    }

    fn append(&mut self, page: Page) {
        for entry in &page.entries {
            let row = &entry.row;
            self.lane_count = self.lane_count.max(row.lane + 1);
            if let Some(last) = row.parents.iter().max() {
                self.lane_count = self.lane_count.max(last + 1);
            }
        }
        self.entries.extend(page.entries);
        self.reader = page.more;
    }

    pub fn more(&self) -> bool {
        self.reader.is_some() || self.loading.is_some()
    }

    pub fn load_more(&mut self, ctx: &Context) {
        if let Some(reader) = self.reader.take() {
            self.loading = Some(Job::spawn(ctx, move || reader.page()));
        }
    }

    pub fn select(&mut self, ctx: &Context, index: usize, inspect: bool) {
        self.seeking = None;
        self.selected = Some(index);
        self.inspector =
            inspect.then(|| Inspector::new(ctx, self.repo.clone(), &self.entries[index].commit));
    }

    pub fn seek(&mut self, ctx: &Context, id: String, inspect: bool) {
        self.seeking = Some((id, Jump::Tip { inspect }));
        self.resolve_selection(ctx, 0);
    }

    pub fn restore(&mut self, ctx: &Context, previous: &mut Self) {
        let index = previous.selected.unwrap_or(previous.top as usize);
        let Some(entry) = previous.entries.get(index) else {
            return;
        };
        // The displayed patch compares immutable objects in the same checkout.
        // It stays valid even when branches have moved since the last read.
        self.inspector = previous.inspector.take();
        self.seeking = Some((
            entry.commit.id.clone(),
            Jump::Restore {
                selected: previous.selected.is_some(),
                rows_above: index as f32 - previous.top,
            },
        ));
        self.resolve_selection(ctx, 0);
    }

    fn resolve_selection(&mut self, ctx: &Context, start: usize) {
        let Some((id, jump)) = self.seeking.take() else {
            return;
        };
        if let Some(i) = self.entries[start..].iter().position(|e| e.commit.id == id) {
            let index = start + i;
            match jump {
                Jump::Tip { inspect } => {
                    self.scroll_to = Some(index);
                    self.select(ctx, index, inspect);
                }
                Jump::Restore {
                    selected,
                    rows_above,
                } => {
                    self.selected = selected.then_some(index);
                    self.scroll_to = None;
                    self.top = (index as f32 - rows_above).max(0.0);
                }
            }
        } else if self.more() {
            self.seeking = Some((id, jump));
            self.load_more(ctx);
        } else {
            self.inspector = None;
            self.warning = Some("The selected commit is no longer reachable.".into());
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        if let Some(result) = self.loading.as_ref().and_then(Job::poll) {
            self.loading = None;
            match result {
                Ok(page) => {
                    let start = self.entries.len();
                    self.append(page);
                    self.resolve_selection(ctx, start);
                }
                Err(e) => {
                    self.seeking = None;
                    self.warning = Some(e.to_string());
                }
            }
        }
    }

    pub fn loading(&self) -> bool {
        self.loading.is_some()
    }
}
