//! Reviews: people judge sounds and animations, the agent reads what they
//! said. An agent puts items up ([`Session::review_open`]), the engine
//! writes one page that plays them (`review_page.html` with the sounds and
//! motions inside), a person rates, tags and comments, and
//! [`Session::review_read`] gives the answers back as data.
//!
//! In the project: `reviews/<name>/round-<n>.json` (what was asked) and
//! `round-<n>.answers.json` (what people said). The pages are big and can
//! be made again, so they live in `.voxel/reviews/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use voxel_audio::hum::listen::{Hints, Kind, listen};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::session::Session;

#[path = "review_media.rs"]
mod media;
#[path = "review_tags.rs"]
mod tags;
use media::{Loaded, Shown};

/// Most items in one round: a person tires long before this.
pub const MAX_ITEMS: usize = 60;
/// Most versions of one item side by side.
pub const MAX_VERSIONS: usize = 4;
/// Largest page, bytes.
pub const MAX_PAGE_BYTES: usize = 96 << 20;
/// Longest note a person may leave, characters.
pub const MAX_NOTE: usize = 2000;
/// Judge name when nobody typed one.
pub const ANYONE: &str = "person";

const PAGE: &str = include_str!("review_page.html");
/// Answers are read, changed and written whole; one writer at a time.
static WRITING: Mutex<()> = Mutex::new(());

/// One thing to play. Give `sound`, `file`, `source`, or `rig` + `clip`.
/// A clip may also have a sound, played with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewMedia {
    /// Short name on the page when there are several versions ("A", "heavier").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A project or built-in sound by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// For built-in sounds: the material they come from ("wood").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// A file in the project: a recording (.wav, .ogg), a video (.mp4,
    /// .webm) or a picture (.gif, .png, .jpg).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// A Hum source, heard without saving it as a sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// An animation: the rig (rig_list)...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<String>,
    /// ...and its clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// With rig + clip and a sound: seconds into the clip when the sound
    /// starts (the moment a kick lands).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_at_s: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewItem {
    /// Name of the item (a-z, 0-9, '-', '_'), the same in every round so
    /// answers can be compared. Default: the sound's or clip's name.
    #[serde(default)]
    pub id: Option<String>,
    /// What it is meant to be, in plain words: "heavy wooden door
    /// closing". People cannot judge a sound without knowing its job.
    pub meant: String,
    /// One line of context, if it helps: "plays when the player falls".
    #[serde(default)]
    pub about: String,
    /// A question of your own for this item, instead of "Is it good?".
    #[serde(default)]
    pub question: Option<String>,
    /// What to play: one thing, or 2 to 4 versions to choose between.
    pub show: Vec<ReviewMedia>,
    /// The real recording or the animation it copies. The page plays both
    /// and also asks how close they are.
    #[serde(default)]
    pub original: Option<ReviewMedia>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct ReviewOpen {
    /// Review name (a-z, 0-9, '-', '_'). Opening one that exists starts
    /// its next round; the page then shows what the person said last time.
    pub name: String,
    /// Heading on the page. Default: made from the name.
    #[serde(default)]
    pub title: Option<String>,
    /// One or two sentences at the top: what you want to know.
    #[serde(default)]
    pub intro: String,
    /// 1 to 60 items. About 10 to 20 is a comfortable sitting.
    pub items: Vec<ReviewItem>,
    /// Problem tags to offer instead of the engine's own (per kind of item).
    #[serde(default)]
    pub problem_tags: Vec<String>,
    /// Praise tags to offer instead of the engine's own.
    #[serde(default)]
    pub praise_tags: Vec<String>,
    /// People score each item from 1 to this, 3 to 10. Default 10. The top
    /// fifth counts as good, the rest of the upper half as okay.
    #[serde(default)]
    pub scale: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    Good,
    Okay,
    Bad,
}

impl Rating {
    fn of(score: u8, scale: u8) -> Self {
        let s = u32::from(score) * 10;
        match u32::from(scale) {
            n if s >= n * 8 => Rating::Good,
            n if s >= n * 5 => Rating::Okay,
            _ => Rating::Bad,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Rating::Good => "good",
            Rating::Okay => "okay",
            Rating::Bad => "bad",
        }
    }
}

/// What one person said about one item.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewAnswer {
    /// From 1 (terrible) to the review's scale, 10 unless it says otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<u8>,
    /// Follows from the score; give it alone when a person only said "good".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// The label of the version they liked best, when there were several;
    /// "" when they liked none of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<String>,
    /// With an original: how it compares. No word on how good it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_to_original: Option<Likeness>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Likeness {
    Same,
    Close,
    Different,
    /// Different, and they like it more than the original.
    Better,
}

impl ReviewAnswer {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReviewAnswerFor {
    /// The item's id.
    pub item: String,
    #[serde(flatten)]
    pub answer: ReviewAnswer,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct ReviewRate {
    pub name: String,
    /// Default: the latest round.
    #[serde(default)]
    pub round: Option<u32>,
    /// Who said it. Default "person".
    #[serde(default)]
    pub by: Option<String>,
    /// What they said, item by item (replaces their earlier answer).
    #[serde(default)]
    pub answers: Vec<ReviewAnswerFor>,
    /// Or the text the page's "Copy my answers" button gave, as pasted.
    #[serde(default)]
    pub pasted: Option<String>,
}

/// What the engine's own ears thought when the item was put up.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct Ears {
    /// Overall score, 0 to 10.
    pub overall: f32,
    pub verdict: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SavedMedia {
    label: String,
    media: ReviewMedia,
    /// Of the samples or motion, to notice later changes.
    hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ears: Option<Ears>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SavedItem {
    id: String,
    meant: String,
    /// sound, music, animation or picture: decides the tags.
    kind: String,
    show: Vec<SavedMedia>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original: Option<SavedMedia>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct SavedRound {
    format: u32,
    name: String,
    round: u32,
    title: String,
    #[serde(default = "ten")]
    scale: u8,
    items: Vec<SavedItem>,
}

fn ten() -> u8 {
    10
}

/// Judge name -> item id -> answer.
type Answers = BTreeMap<String, BTreeMap<String, ReviewAnswer>>;

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ReviewPage {
    pub name: String,
    pub round: u32,
    pub items: usize,
    /// The page as one file, relative to the project. It works anywhere,
    /// also opened straight from disk or published on the web; there the
    /// person presses "Copy my answers" and you pass the text to
    /// review_rate as `pasted`.
    pub page_file: String,
    pub page_kb: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ReviewSaid {
    pub by: String,
    #[serde(flatten)]
    pub answer: ReviewAnswer,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ReviewBefore {
    pub round: u32,
    /// Scores in that round went from 1 to this.
    pub scale: u8,
    pub said: Vec<ReviewSaid>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ReviewItemResult {
    pub id: String,
    pub meant: String,
    /// sound, music, animation or picture.
    pub kind: String,
    /// good, okay, bad, mixed (people disagree by more than a step) or
    /// unrated.
    pub verdict: String,
    /// The average score, when people gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    pub said: Vec<ReviewSaid>,
    /// What was played, by version label.
    pub shown: BTreeMap<String, ReviewMedia>,
    /// What each problem tag usually means and what to change.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub do_next: Vec<String>,
    /// The engine's ears when the item was put up (sounds only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ears: Option<Ears>,
    /// Set when the ears and the person disagree. The person is right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ears_wrong: Option<String>,
    /// The same item in the latest earlier round it was in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<ReviewBefore>,
    /// The sound or clip was changed or deleted since it was judged.
    pub changed_since: bool,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ReviewResult {
    pub name: String,
    pub round: u32,
    pub title: String,
    /// Scores go from 1 to this.
    pub scale: u8,
    /// One or two lines: how it went, and what to work on first.
    pub summary: String,
    /// Every item has a rating.
    pub done: bool,
    pub rated: usize,
    /// Items nobody rated yet.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unrated: Vec<String>,
    /// Bad first, then mixed, okay, good, unrated.
    pub items: Vec<ReviewItemResult>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ReviewInfo {
    pub name: String,
    pub title: String,
    pub rounds: u32,
    /// In the latest round.
    pub items: usize,
    pub rated: usize,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct TagCount {
    pub tag: String,
    pub times: usize,
    /// Items it was used on, "review/item".
    pub on: Vec<String>,
}

/// What people here like and dislike, over every round of every review.
#[derive(Clone, Debug, Default, Serialize, JsonSchema)]
pub struct Taste {
    pub good: usize,
    pub okay: usize,
    pub bad: usize,
    /// Most used first.
    pub problems: Vec<TagCount>,
    pub praise: Vec<TagCount>,
    /// Notes people wrote, newest rounds last: "review/item (rating): note".
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct ReviewList {
    pub reviews: Vec<ReviewInfo>,
    /// By kind of item: sound, music, animation, picture.
    pub taste: BTreeMap<String, Taste>,
}

fn io(p: &Path, e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))
}

fn read_json<T: serde::de::DeserializeOwned>(p: &Path) -> ApiResult<Option<T>> {
    match std::fs::read(p) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io(p, e)),
    }
}

fn write_json<T: Serialize>(p: &Path, v: &T) -> ApiResult<()> {
    let text = serde_json::to_vec_pretty(v).map_err(|e| ApiError::internal(e.to_string()))?;
    if let Some(d) = p.parent() {
        voxel_project::fsutil::create_dir_all(d).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
    }
    voxel_project::fsutil::atomic_write(p, &text).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))
}

fn dir_of(root: &Path, name: &str) -> PathBuf {
    root.join("reviews").join(name)
}

/// The project's reviews, by name.
fn names(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(root.join("reviews"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| voxel_project::validate_name("review", n).is_ok())
        .collect();
    out.sort();
    out
}

/// The rounds a review has, oldest first.
fn rounds(root: &Path, name: &str) -> Vec<u32> {
    let mut out: Vec<u32> = std::fs::read_dir(dir_of(root, name))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_prefix("round-")?.strip_suffix(".json")?.parse().ok())
        .collect();
    out.sort_unstable();
    out
}

/// A round of a review on disk, for the page's server: it answers a
/// browser without going through the session.
#[derive(Clone, Debug, PartialEq)]
pub struct ReviewDesk {
    root: PathBuf,
    pub name: String,
    pub round: u32,
}

impl ReviewDesk {
    fn find(root: PathBuf, name: &str, round: Option<u32>) -> ApiResult<Self> {
        voxel_project::validate_name("review", name).map_err(|e| ApiError::from(e).with_field("name"))?;
        let have = rounds(&root, name);
        let Some(&last) = have.last() else {
            return Err(ApiError::new(ErrorCode::NotFound, format!("there is no review '{name}'"))
                .with_field("name")
                .with_hint("review_list shows the reviews; review_open starts one"));
        };
        let round = round.unwrap_or(last);
        if !have.contains(&round) {
            return Err(ApiError::new(ErrorCode::NotFound, format!("review '{name}' has no round {round}"))
                .with_field("round")
                .with_hint(format!("it has {} round(s); the latest is {last}", have.len())));
        }
        Ok(Self {
            root,
            name: name.to_string(),
            round,
        })
    }

    /// A round of a project on disk, without a session: the newest review
    /// when `name` is left out.
    pub fn open(project: &Path, name: Option<&str>, round: Option<u32>) -> ApiResult<Self> {
        let root = project.canonicalize().map_err(|e| io(project, e))?;
        let newest = || {
            let made = |n: &String| {
                let last = *rounds(&root, n).last()?;
                std::fs::metadata(dir_of(&root, n).join(format!("round-{last}.json")))
                    .ok()?
                    .modified()
                    .ok()
            };
            names(&root).into_iter().filter(|n| made(n).is_some()).max_by_key(made)
        };
        let name = name.map(str::to_string).or_else(newest).ok_or_else(|| {
            ApiError::new(ErrorCode::NotFound, format!("{} has no reviews yet", root.display()))
                .with_hint("an agent makes one with review_open")
        })?;
        let desk = Self::find(root, &name, round)?;
        if !desk.page_path().is_file() {
            return Err(desk.no_page());
        }
        Ok(desk)
    }

    fn no_page(&self) -> ApiError {
        ApiError::new(
            ErrorCode::NotFound,
            format!("the page of '{}' round {} is not on this computer", self.name, self.round),
        )
        .with_hint("pages are not shared with the project; open the next round with review_open")
    }

    pub fn page_path(&self) -> PathBuf {
        self.root
            .join(".voxel/reviews")
            .join(format!("{}-round-{}.html", self.name, self.round))
    }

    fn saved(&self) -> ApiResult<SavedRound> {
        let p = dir_of(&self.root, &self.name).join(format!("round-{}.json", self.round));
        read_json(&p)?.ok_or_else(|| ApiError::new(ErrorCode::NotFound, format!("{} is gone", p.display())))
    }

    fn answers_path(&self) -> PathBuf {
        dir_of(&self.root, &self.name).join(format!("round-{}.answers.json", self.round))
    }

    fn answers(&self) -> ApiResult<Answers> {
        Ok(read_json(&self.answers_path())?.unwrap_or_default())
    }

    /// One person's answers so far, by item.
    pub fn answers_by(&self, by: &str) -> ApiResult<BTreeMap<String, ReviewAnswer>> {
        Ok(self.answers()?.remove(&judge(Some(by))?).unwrap_or_default())
    }

    /// How many items have a rating from anyone, of how many.
    pub fn progress(&self) -> ApiResult<(usize, usize)> {
        let saved = self.saved()?;
        let a = self.answers()?;
        let rated = |id: &String| a.values().any(|m| m.get(id).is_some_and(|x| x.rating.is_some()));
        Ok((saved.items.iter().filter(|i| rated(&i.id)).count(), saved.items.len()))
    }

    /// Record answers from one person, each replacing their earlier one.
    pub fn answer(&self, by: Option<&str>, list: &[ReviewAnswerFor]) -> ApiResult<()> {
        let by = judge(by)?;
        let saved = self.saved()?;
        for (i, a) in list.iter().enumerate() {
            let field = |f: &str| format!("answers[{i}].{f}");
            let Some(item) = saved.items.iter().find(|s| s.id == a.item) else {
                let have: Vec<&str> = saved.items.iter().map(|s| s.id.as_str()).collect();
                return Err(ApiError::invalid(
                    field("item"),
                    format!("round {} of '{}' has no item '{}'", self.round, self.name, a.item),
                )
                .with_hint(format!("its items: {}", have.join(", "))));
            };
            if a.answer.note.chars().count() > MAX_NOTE {
                return Err(ApiError::invalid(field("note"), format!("at most {MAX_NOTE} characters")));
            }
            if a.answer.tags.len() > 40 || a.answer.tags.iter().any(|t| t.chars().count() > 60) {
                return Err(ApiError::invalid(field("tags"), "at most 40 tags of 60 characters"));
            }
            if let Some(p) = &a.answer.pick
                && !p.is_empty()
                && !item.show.iter().any(|m| m.label == *p)
            {
                let have: Vec<&str> = item.show.iter().map(|m| m.label.as_str()).collect();
                return Err(ApiError::invalid(field("pick"), format!("'{p}' is not a version of '{}'", a.item))
                    .with_hint(format!("its versions: {}", have.join(", "))));
            }
            if a.answer.score.is_some_and(|s| s < 1 || s > saved.scale) {
                return Err(ApiError::invalid(
                    field("score"),
                    format!("a whole number from 1 to {}", saved.scale),
                ));
            }
            if a.answer.next_to_original.is_some() && item.original.is_none() {
                return Err(ApiError::invalid(
                    field("next_to_original"),
                    format!("'{}' was not shown beside an original", a.item),
                ));
            }
        }
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.answers()?;
        if !all.contains_key(&by) && all.len() >= 200 {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                "a round takes answers from at most 200 people",
            ));
        }
        let mine = all.entry(by.clone()).or_default();
        for a in list {
            if a.answer.is_empty() {
                mine.remove(&a.item);
            } else {
                let mut x = a.answer.clone();
                if let Some(s) = x.score {
                    x.rating = Some(Rating::of(s, saved.scale));
                }
                mine.insert(a.item.clone(), x);
            }
        }
        if mine.is_empty() {
            all.remove(&by);
        }
        write_json(&self.answers_path(), &all)
    }
}

fn judge(by: Option<&str>) -> ApiResult<String> {
    let n = by.unwrap_or("").trim();
    if n.is_empty() {
        return Ok(ANYONE.into());
    }
    if n.chars().count() > 40 || n.chars().any(char::is_control) {
        return Err(ApiError::invalid("by", "a name of at most 40 characters"));
    }
    Ok(n.to_string())
}

/// Everyone's answers to one item.
fn said(a: &Answers, id: &str) -> Vec<ReviewSaid> {
    a.iter()
        .filter_map(|(by, m)| {
            Some(ReviewSaid {
                by: by.clone(),
                answer: m.get(id)?.clone(),
            })
        })
        .collect()
}

fn verdict(said: &[ReviewSaid]) -> &'static str {
    let mut r: Vec<Rating> = said.iter().filter_map(|s| s.answer.rating).collect();
    r.sort();
    match (r.first(), r.last()) {
        (Some(Rating::Good), Some(Rating::Bad)) => "mixed",
        // The middle one; with an even count the worse of the two.
        (Some(_), Some(_)) => r[r.len() / 2].word(),
        _ => "unrated",
    }
}

fn mean(v: impl Iterator<Item = f32>) -> Option<f32> {
    let (sum, n) = v.fold((0.0, 0.0), |(s, n), x| (s + x, n + 1.0));
    (n > 0.0).then(|| (sum / n * 10.0).round() / 10.0)
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

impl Session {
    /// Put items up for people to judge: saves the round and writes its page.
    pub fn review_open(&self, a: &ReviewOpen) -> ApiResult<ReviewPage> {
        self.writable_root()?;
        let root = self.project_root()?;
        voxel_project::validate_name("review", &a.name).map_err(|e| ApiError::from(e).with_field("name"))?;
        if a.items.is_empty() || a.items.len() > MAX_ITEMS {
            return Err(ApiError::invalid("items", format!("1 to {MAX_ITEMS} items"))
                .with_hint("about 10 to 20 is a comfortable sitting; put the rest in another review"));
        }
        let scale = a.scale.unwrap_or(ten());
        if !(3..=10).contains(&scale) {
            return Err(ApiError::invalid("scale", "3 to 10"));
        }
        for (f, t) in [("problem_tags", &a.problem_tags), ("praise_tags", &a.praise_tags)] {
            if t.len() > 30 || t.iter().any(|t| t.trim().is_empty() || t.chars().count() > 60) {
                return Err(ApiError::invalid(f, "at most 30 tags of 1 to 60 characters"));
            }
        }
        let earlier = rounds(&root, &a.name);
        let round = earlier.last().map_or(1, |r| r + 1);
        let title = a.title.clone().unwrap_or_else(|| tags::title(&a.name));
        let mut ids = BTreeSet::new();
        let mut items = Vec::new();
        let mut on_page = Vec::new();
        let mut notes = Vec::new();
        let mut bytes = PAGE.len();
        for (i, it) in a.items.iter().enumerate() {
            let at = |f: &str| format!("items[{i}].{f}");
            if it.meant.trim().is_empty() {
                return Err(ApiError::invalid(at("meant"), "say what it is meant to be")
                    .with_hint("people cannot judge without it, for example \"heavy wooden door closing\""));
            }
            if it.show.is_empty() || it.show.len() > MAX_VERSIONS {
                return Err(ApiError::invalid(
                    at("show"),
                    format!("one thing to play, or up to {MAX_VERSIONS} versions"),
                ));
            }
            let mut shown: Vec<(SavedMedia, Loaded)> = Vec::new();
            for (k, m) in it.show.iter().enumerate() {
                let label = match &m.label {
                    Some(l) if !l.trim().is_empty() && l.chars().count() <= 40 => l.trim().to_string(),
                    Some(_) => return Err(ApiError::invalid(at(&format!("show[{k}].label")), "1 to 40 characters")),
                    None => ((b'A' + k as u8) as char).to_string(),
                };
                if shown.iter().any(|(s, _)| s.label == label) {
                    return Err(ApiError::invalid(
                        at(&format!("show[{k}].label")),
                        format!("two versions are called '{label}'"),
                    ));
                }
                let l = self.review_load(m, &at(&format!("show[{k}]")))?;
                shown.push((saved_media(label, m, &l), l));
            }
            let id = match &it.id {
                Some(id) => id.clone(),
                None => media::default_id(&it.show[0]).ok_or_else(|| {
                    ApiError::invalid(at("id"), "give this item an id").with_hint("a-z, 0-9, '-' and '_', for example \"door_close\"")
                })?,
            };
            voxel_project::validate_name("item", &id).map_err(|e| ApiError::from(e).with_field(at("id")))?;
            if !ids.insert(id.clone()) {
                return Err(ApiError::invalid(at("id"), format!("two items are called '{id}'"))
                    .with_hint("give each an id of its own; versions of one thing go together in one item's `show`"));
            }
            let original = match &it.original {
                Some(m) => {
                    let l = self.review_load(m, &at("original"))?;
                    Some((saved_media("original".into(), m, &l), l))
                }
                None => None,
            };
            // Something to look at and something only to hear cannot share
            // one player.
            let looks = |l: &Loaded| !matches!(l.shown, Shown::Sound);
            let all = || shown.iter().chain(&original).map(|(_, l)| l);
            if all().any(looks) != all().all(looks) {
                return Err(
                    ApiError::invalid(at("show"), "an item is either all sounds or all things to look at")
                        .with_hint("give an animation its sound with `sound` next to `rig` and `clip`, or make two items"),
                );
            }
            let kind = shown[0].1.kind();
            if let Some(e) = &shown[0].0.ears
                && e.overall < 6.0
            {
                notes.push(format!(
                    "'{id}': the engine's ears already give it {:.1} of 10 ({}); fix that first and save the person's time",
                    e.overall, e.verdict
                ));
            }
            // A copy beside the wrong original wastes the person's answer.
            if let Some((_, o)) = &original
                && !o.samples.is_empty()
            {
                for (s, l) in &shown {
                    let alike = voxel_audio::hum::compare::compare(&o.samples, &l.samples).similarity;
                    if alike < 50.0 {
                        notes.push(format!(
                            "'{id}': '{}' measures only {alike:.0} of 100 like its original; check it is a copy of that very recording. If it is only the same kind of sound, leave the original out",
                            s.label
                        ));
                    }
                }
            }
            let before = self.review_before(&root, &a.name, &earlier, &id)?;
            let last: Vec<_> = before
                .iter()
                .flat_map(|b| &b.said)
                .map(|s| json!({"by": s.by, "rating": s.answer.rating, "tags": s.answer.tags, "note": s.answer.note}))
                .collect();
            let or = |own: &[String], default: &[&str]| -> Vec<String> {
                if own.is_empty() {
                    default.iter().map(|s| s.to_string()).collect()
                } else {
                    own.to_vec()
                }
            };
            let page_media = |(s, l): &(SavedMedia, Loaded)| {
                let mut v = l.page.clone();
                v["label"] = json!(s.label);
                v
            };
            let entry = json!({
                "id": id, "meant": it.meant.trim(), "about": it.about.trim(), "question": it.question, "kind": kind,
                "show": shown.iter().map(page_media).collect::<Vec<_>>(),
                "original": original.as_ref().map(page_media),
                "problems": or(&a.problem_tags, tags::problems(kind)),
                "praise": or(&a.praise_tags, tags::praise(kind)),
                "last": last,
            });
            // Closing tags inside a script element would end it.
            let text = entry.to_string().replace('<', "\\u003c");
            bytes += text.len();
            if bytes > MAX_PAGE_BYTES {
                return Err(ApiError::new(
                    ErrorCode::LimitExceeded,
                    format!("the page would be over {} MB at item '{id}'", MAX_PAGE_BYTES >> 20),
                )
                .with_field("items")
                .with_hint("split it into two reviews, or use shorter sounds and videos"));
            }
            on_page.push(text);
            items.push(SavedItem {
                id,
                meant: it.meant.trim().to_string(),
                kind: kind.into(),
                show: shown.into_iter().map(|s| s.0).collect(),
                original: original.map(|s| s.0),
            });
        }
        if a.items.len() > 25 {
            notes.push(format!(
                "{} items is a long sitting; people judge the last ones less carefully",
                a.items.len()
            ));
        }
        let head = json!({"name": a.name, "round": round, "title": title, "intro": a.intro, "scale": scale})
            .to_string()
            .replace('<', "\\u003c");
        let data = format!("{{\"review\":{head},\"items\":[{}]}}", on_page.join(","));
        let html = PAGE.replacen("__TITLE__", &tags::escape(&title), 1).replacen("__DATA__", &data, 1);
        self.output_dir("reviews")?;
        let desk = ReviewDesk {
            root: root.clone(),
            name: a.name.clone(),
            round,
        };
        let page = desk.page_path();
        voxel_project::fsutil::atomic_write(&page, html.as_bytes()).map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?;
        let n = items.len();
        write_json(
            &dir_of(&root, &a.name).join(format!("round-{round}.json")),
            &SavedRound {
                format: 2,
                name: a.name.clone(),
                round,
                title,
                scale,
                items,
            },
        )?;
        Ok(page_info(&desk, n, html.len(), notes))
    }

    /// A round's page, for serving it (again).
    pub fn review_desk(&self, name: &str, round: Option<u32>) -> ApiResult<(ReviewDesk, ReviewPage)> {
        let desk = ReviewDesk::find(self.project_root()?, name, round)?;
        let n = desk.saved()?.items.len();
        let p = desk.page_path();
        let size = std::fs::metadata(&p).map_err(|_| desk.no_page())?;
        let info = page_info(&desk, n, size.len() as usize, Vec::new());
        Ok((desk, info))
    }

    /// A review's round, to watch its answers come in.
    pub fn review_find(&self, name: &str, round: Option<u32>) -> ApiResult<ReviewDesk> {
        ReviewDesk::find(self.project_root()?, name, round)
    }

    /// The same item in the latest earlier round that has answers to it.
    fn review_before(&self, root: &Path, name: &str, earlier: &[u32], id: &str) -> ApiResult<Option<ReviewBefore>> {
        for &round in earlier.iter().rev() {
            let desk = ReviewDesk {
                root: root.to_path_buf(),
                name: name.into(),
                round,
            };
            let s = said(&desk.answers()?, id);
            if !s.is_empty() {
                let scale = desk.saved()?.scale;
                return Ok(Some(ReviewBefore { round, scale, said: s }));
            }
        }
        Ok(None)
    }

    /// Record what a person said (in a message, or copied from the page).
    pub fn review_rate(&self, a: &ReviewRate) -> ApiResult<ReviewResult> {
        self.writable_root()?;
        let (mut round, mut by, mut list) = (a.round, a.by.clone(), a.answers.clone());
        if let Some(text) = &a.pasted {
            #[derive(Deserialize)]
            struct Pasted {
                review: String,
                round: u32,
                #[serde(default)]
                by: Option<String>,
                answers: Vec<ReviewAnswerFor>,
            }
            let bad = |e: String| {
                ApiError::invalid("pasted", e).with_hint("pass the whole text the page's \"Copy my answers\" button gave, or use `answers`")
            };
            let from = text
                .find("{\"review\"")
                .ok_or_else(|| bad("there are no answers in this text".into()))?;
            let p = serde_json::Deserializer::from_str(&text[from..])
                .into_iter::<Pasted>()
                .next()
                .unwrap_or_else(|| Err(serde::de::Error::custom("empty")))
                .map_err(|e| bad(e.to_string()))?;
            if p.review != a.name {
                return Err(bad(format!("these answers are for the review '{}', not '{}'", p.review, a.name)));
            }
            if let Some(r) = round
                && r != p.round
            {
                return Err(bad(format!("these answers are for round {}, not {r}", p.round)));
            }
            round = Some(p.round);
            by = by.or(p.by);
            list.extend(p.answers);
        }
        if list.is_empty() {
            return Err(ApiError::invalid("answers", "nothing to record").with_hint(
                "give answers: [{\"item\": \"coin\", \"score\": 8, \"tags\": [], \"note\": \"\"}] or pasted: the text from the page",
            ));
        }
        let desk = ReviewDesk::find(self.project_root()?, &a.name, round)?;
        desk.answer(by.as_deref(), &list)?;
        self.review_read(&a.name, Some(desk.round))
    }

    /// What people said, bad first, with what to do about it.
    pub fn review_read(&self, name: &str, round: Option<u32>) -> ApiResult<ReviewResult> {
        let root = self.project_root()?;
        let desk = ReviewDesk::find(root.clone(), name, round)?;
        let saved = desk.saved()?;
        let answers = desk.answers()?;
        let earlier: Vec<u32> = rounds(&root, name).into_iter().filter(|r| *r < desk.round).collect();
        let mut items = Vec::new();
        for it in &saved.items {
            let said = said(&answers, &it.id);
            let v = verdict(&said);
            let mut do_next = Vec::new();
            let used: BTreeSet<&str> = said.iter().flat_map(|s| s.answer.tags.iter().map(String::as_str)).collect();
            let used_none = used.is_empty() && said.iter().all(|s| s.answer.note.is_empty());
            let quality = used.iter().any(|t| tags::means(&it.kind, t).is_some());
            for t in used {
                if let Some(m) = tags::means(&it.kind, t) {
                    do_next.push(format!("{t}: {m}"));
                }
            }
            if used_none && matches!(v, "bad" | "mixed") {
                do_next.push(
                    "no reason given: do not guess at one fix; ask them, or show 2 to 4 clearly different directions next round".into(),
                );
            }
            if !used_none
                && !said.iter().any(|s| s.answer.tags.iter().any(|t| !tags::is_praise(&it.kind, t)))
                && matches!(v, "bad" | "okay")
            {
                do_next.push(format!(
                    "rated {v} but every tag is praise: read the note, and ask what is missing before you change it"
                ));
            }
            // With several versions the ears' word is about the one picked.
            let picked: BTreeSet<&str> = said
                .iter()
                .filter_map(|s| s.answer.pick.as_deref())
                .filter(|p| !p.is_empty())
                .collect();
            let judged = match (it.show.len(), picked.len()) {
                (1, _) => it.show.first(),
                (_, 1) => it.show.iter().find(|m| picked.contains(m.label.as_str())),
                // None was good enough: the one the ears liked least.
                (_, 0) if v == "bad" => it.show.iter().filter(|m| m.ears.is_some()).min_by(|a, b| {
                    let o = |m: &SavedMedia| m.ears.as_ref().map_or(10.0, |e| e.overall);
                    o(a).total_cmp(&o(b))
                }),
                _ => None,
            };
            let ears = judged.and_then(|m| m.ears.clone());
            // In rounds before the scale, "bad" next to an original meant
            // different: no word on the sound unless a problem tag says so.
            let likeness = saved.format < 2 && it.original.is_some();
            let ears_wrong = match (&ears, v) {
                (Some(e), "bad") if e.overall >= 8.0 && (!likeness || quality) => Some(format!(
                    "the ears gave it {:.1} of 10 but people call it bad: trust the people, and do not count on the ears for this kind of sound",
                    e.overall
                )),
                (Some(e), "good") if e.overall < 6.0 && !likeness => Some(format!(
                    "the ears gave it only {:.1} of 10 but people like it: keep it, and ignore the ears' complaint here",
                    e.overall
                )),
                _ => None,
            };
            let before = self.review_before(&root, name, &earlier, &it.id)?;
            let all = it.show.iter().chain(&it.original);
            let changed_since = all
                .into_iter()
                .any(|m| self.review_load(&m.media, "").map_or(true, |l| l.hash != m.hash));
            items.push(ReviewItemResult {
                id: it.id.clone(),
                meant: it.meant.clone(),
                kind: it.kind.clone(),
                verdict: v.into(),
                score: mean(said.iter().filter_map(|s| s.answer.score.map(f32::from))),
                shown: it
                    .show
                    .iter()
                    .chain(&it.original)
                    .map(|m| (m.label.clone(), m.media.clone()))
                    .collect(),
                said,
                do_next,
                ears,
                ears_wrong,
                before,
                changed_since,
            });
        }
        let order = ["bad", "mixed", "okay", "good", "unrated"];
        let place = |i: &ReviewItemResult| order.iter().position(|o| *o == i.verdict);
        items.sort_by(|a, b| {
            let score = |i: &ReviewItemResult| i.score.unwrap_or(f32::MAX);
            place(a).cmp(&place(b)).then(score(a).total_cmp(&score(b)))
        });
        let unrated: Vec<String> = items.iter().filter(|i| i.verdict == "unrated").map(|i| i.id.clone()).collect();
        let rated = items.len() - unrated.len();
        Ok(ReviewResult {
            name: name.into(),
            round: desk.round,
            title: saved.title,
            scale: saved.scale,
            summary: summary(&items, rated, saved.scale),
            done: unrated.is_empty(),
            rated,
            unrated,
            items,
        })
    }

    /// Every review, and what people's answers say about their taste.
    pub fn review_list(&self) -> ApiResult<ReviewList> {
        let root = self.project_root()?;
        let mut reviews = Vec::new();
        let mut taste: BTreeMap<String, Taste> = BTreeMap::new();
        for name in names(&root) {
            let all = rounds(&root, &name);
            for &round in &all {
                let desk = ReviewDesk {
                    root: root.clone(),
                    name: name.clone(),
                    round,
                };
                let saved = desk.saved()?;
                let answers = desk.answers()?;
                for it in &saved.items {
                    for s in said(&answers, &it.id) {
                        let t = taste.entry(it.kind.clone()).or_default();
                        match s.answer.rating {
                            Some(Rating::Good) => t.good += 1,
                            Some(Rating::Okay) => t.okay += 1,
                            Some(Rating::Bad) => t.bad += 1,
                            None => {}
                        }
                        let on = format!("{name}/{}", it.id);
                        for tag in &s.answer.tags {
                            let list = if tags::is_praise(&it.kind, tag) {
                                &mut t.praise
                            } else {
                                &mut t.problems
                            };
                            match list.iter_mut().find(|c| c.tag == *tag) {
                                Some(c) => {
                                    c.times += 1;
                                    if !c.on.contains(&on) {
                                        c.on.push(on.clone());
                                    }
                                }
                                None => list.push(TagCount {
                                    tag: tag.clone(),
                                    times: 1,
                                    on: vec![on.clone()],
                                }),
                            }
                        }
                        if !s.answer.note.is_empty() {
                            let mut r = s.answer.rating.map_or("unrated", Rating::word).to_string();
                            if let Some(x) = s.answer.score {
                                r += &format!(", {x} of {}", saved.scale);
                            }
                            t.notes.push(format!("{on} ({r}): {}", s.answer.note));
                        }
                    }
                }
                if Some(&round) == all.last() {
                    reviews.push(ReviewInfo {
                        name: name.clone(),
                        title: saved.title.clone(),
                        rounds: all.len() as u32,
                        items: saved.items.len(),
                        rated: desk.progress()?.0,
                    });
                }
            }
        }
        for t in taste.values_mut() {
            t.problems.sort_by(|a, b| b.times.cmp(&a.times).then_with(|| a.tag.cmp(&b.tag)));
            t.praise.sort_by(|a, b| b.times.cmp(&a.times).then_with(|| a.tag.cmp(&b.tag)));
            let extra = t.notes.len().saturating_sub(60);
            t.notes.drain(..extra);
        }
        Ok(ReviewList { reviews, taste })
    }
}

fn saved_media(label: String, m: &ReviewMedia, l: &Loaded) -> SavedMedia {
    let ears = (matches!(l.shown, Shown::Sound) && !l.samples.is_empty()).then(|| {
        let h = listen(
            &l.samples,
            &Hints {
                kind: Kind::Auto,
                tempo: None,
                bar_beats: None,
                looped: false,
            },
        );
        Ears {
            overall: (h.scores.overall * 10.0).round() / 10.0,
            verdict: h.verdict,
        }
    });
    SavedMedia {
        label,
        media: m.clone(),
        hash: l.hash.clone(),
        ears,
    }
}

fn page_info(desk: &ReviewDesk, items: usize, bytes: usize, notes: Vec<String>) -> ReviewPage {
    let p = desk.page_path();
    ReviewPage {
        name: desk.name.clone(),
        round: desk.round,
        items,
        page_file: p.strip_prefix(&desk.root).unwrap_or(&p).to_string_lossy().replace('\\', "/"),
        page_kb: bytes.div_ceil(1024),
        notes,
    }
}

fn summary(items: &[ReviewItemResult], rated: usize, scale: u8) -> String {
    if rated == 0 {
        return format!("nobody has rated any of the {} yet", plural(items.len(), "item"));
    }
    let n = |v: &str| items.iter().filter(|i| i.verdict == v).count();
    let mut parts = Vec::new();
    for v in ["good", "okay", "bad", "mixed"] {
        if n(v) > 0 {
            parts.push(format!("{} {v}", n(v)));
        }
    }
    let mut s = format!("{rated} of {} rated: {}", plural(items.len(), "item"), parts.join(", "));
    if let Some(m) = mean(items.iter().filter_map(|i| i.score)) {
        s += &format!(", {m} of {scale} on average");
    }
    if let Some(w) = items.iter().find(|i| matches!(i.verdict.as_str(), "bad" | "mixed" | "okay")) {
        let tags: BTreeSet<&str> = w.said.iter().flat_map(|a| a.answer.tags.iter().map(String::as_str)).collect();
        let note = w.said.iter().map(|a| a.answer.note.as_str()).find(|n| !n.is_empty());
        s += &format!(". Work first on '{}' ({}", w.id, w.verdict);
        if let Some(x) = w.score {
            s += &format!(", {x} of {scale}");
        }
        s.push(')');
        if !tags.is_empty() {
            s += &format!(": {}", tags.into_iter().collect::<Vec<_>>().join(", "));
        }
        if let Some(n) = note {
            s += &format!("; they wrote \"{n}\"");
        }
    }
    let wrong = items.iter().filter(|i| i.ears_wrong.is_some()).count();
    if wrong > 0 {
        s += &format!(". The engine's ears were wrong about {}", plural(wrong, "item"));
    }
    s
}
