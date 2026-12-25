//! Smooth people saved with a project: `assets/people/<name>.json`, a
//! [`Person`] in words and numbers. A rig names one with `smooth`.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::error::{ApiError, ApiResult, ErrorCode};
use crate::people::mould::Saved;
use crate::people::{Person, Source, colour};
use crate::session::Session;

/// Largest file of a person.
pub const MAX_PERSON_BYTES: usize = 256 * 1024;

/// How old a file must be before it is kept in memory: past the coarsest
/// file clock (2 s on FAT), so a second write is never missed.
const SETTLED: Duration = Duration::from_secs(2);

/// People already read, by path, with the change time and length they had.
pub(crate) type PersonCache = Mutex<HashMap<PathBuf, ((SystemTime, u64), Arc<Person>)>>;

/// What is wrong with a person, without making the mesh.
fn check(p: &Person) -> ApiResult<()> {
    voxel_human::parse(&p.body)
        .map_err(|e| ApiError::invalid("person.body", e).with_hint("model_language {\"example\": \"person\"} lists every word"))?;
    let named = [("skin", &p.skin), ("eyes", &p.eyes), ("hair_colour", &p.hair_colour)];
    let mut colours: Vec<(String, &String)> = named.into_iter().map(|(n, c)| (n.to_string(), c)).collect();
    colours.extend(p.lips.iter().map(|c| ("lips".to_string(), c)));
    colours.extend(p.beard_colour.iter().map(|c| ("beard_colour".to_string(), c)));
    for (i, w) in p.wear.iter().enumerate() {
        colours.push((format!("wear[{i}].colour"), &w.colour));
        colours.extend(w.trim.iter().map(|c| (format!("wear[{i}].trim"), c)));
        colours.extend(w.buttons.iter().map(|c| (format!("wear[{i}].buttons"), c)));
    }
    for (field, hand) in [("hand_l", &p.hand_l), ("hand_r", &p.hand_r)] {
        if let Some(h) = hand {
            voxel_human::hand::Hand::parse(h).map_err(|e| ApiError::invalid(format!("person.{field}"), e))?;
        }
    }
    for (field, c) in colours {
        colour(c).map_err(|e| ApiError::invalid(format!("person.{field}"), e))?;
    }
    Ok(())
}

impl Session {
    fn person_path(&self, name: &str) -> ApiResult<PathBuf> {
        voxel_project::validate_name("person", name)?;
        Ok(self.project_root()?.join("assets/people").join(format!("{name}.json")))
    }

    /// Names of the project's smooth people, sorted.
    pub fn person_list(&self) -> ApiResult<Vec<String>> {
        let mut out: Vec<String> = std::fs::read_dir(self.project_root()?.join("assets/people"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".json")?.to_string()))
            .filter(|n| voxel_project::validate_name("person", n).is_ok())
            .collect();
        out.sort();
        Ok(out)
    }

    /// A smooth person by name. The file is read again only after it
    /// changed, so a game can ask every frame.
    pub fn person_get(&self, name: &str) -> ApiResult<Arc<Person>> {
        let p = self.person_path(name)?;
        let io = |e: std::io::Error| match e.kind() {
            ErrorKind::NotFound => {
                ApiError::new(ErrorCode::NotFound, format!("there is no smooth person '{name}'")).with_hint("make one with person_save")
            }
            _ => ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display())),
        };
        let meta = std::fs::metadata(&p).map_err(io)?;
        let stamp = (meta.modified().map_err(io)?, meta.len());
        if let Some((seen, person)) = self.people.lock().expect("people cache").get(&p)
            && *seen == stamp
        {
            return Ok(person.clone());
        }
        let text = std::fs::read_to_string(&p).map_err(io)?;
        let person: Person = serde_json::from_str(&text).map_err(|e| ApiError::new(ErrorCode::Corrupt, format!("{}: {e}", p.display())))?;
        let person = Arc::new(person);
        if stamp.0.elapsed().is_ok_and(|age| age > SETTLED) {
            self.people.lock().expect("people cache").insert(p, (stamp, person.clone()));
        }
        Ok(person)
    }

    /// The file of a saved Clay model with `output smooth`.
    pub fn clay_smooth(&self, name: &str) -> ApiResult<Saved> {
        voxel_project::validate_name("model", name)?;
        let path = self.project_root()?.join("assets/clay").join(format!("{name}.glb"));
        let meta = std::fs::metadata(&path).map_err(|_| {
            ApiError::new(ErrorCode::NotFound, format!("there is no smooth Clay model '{name}'"))
                .with_hint("write it with model_write and a line `output smooth` in its text")
        })?;
        let stamp = (
            meta.modified().map_err(|e| ApiError::new(ErrorCode::Io, e.to_string()))?,
            meta.len(),
        );
        Ok(Saved { path, stamp })
    }

    /// What a rig's `smooth` names: a dressed person, or "clay/NAME".
    pub fn smooth_source(&self, name: &str) -> ApiResult<Source> {
        match name.strip_prefix(crate::session::clay::CLAY) {
            Some(n) => self.clay_smooth(n).map(Source::Clay),
            None => {
                let p = self.person_get(name)?;
                let worn = p.clay.as_deref().map(|c| self.clay_smooth(c)).transpose()?;
                Ok(Source::Person(p, worn))
            }
        }
    }

    /// Removes a person's file, if there is one.
    pub(crate) fn person_forget(&self, name: &str) -> ApiResult<()> {
        self.writable_root()?;
        let p = self.person_path(name)?;
        self.people.lock().expect("people cache").remove(&p);
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()))),
            _ => Ok(()),
        }
    }

    /// Create or replace a smooth person. Returns the file, relative to the
    /// project.
    pub fn person_save(&self, name: &str, person: &Person) -> ApiResult<String> {
        self.writable_root()?;
        let p = self.person_path(name)?;
        check(person)?;
        let text = serde_json::to_string_pretty(person).map_err(|e| ApiError::internal(e.to_string()))? + "\n";
        if text.len() > MAX_PERSON_BYTES {
            return Err(ApiError::new(
                ErrorCode::LimitExceeded,
                format!("a person is at most {} KB", MAX_PERSON_BYTES / 1024),
            ));
        }
        let io = |e: voxel_project::ProjectError| ApiError::new(ErrorCode::Io, e.to_string());
        voxel_project::fsutil::create_dir_all(p.parent().expect("a file in a folder")).map_err(io)?;
        voxel_project::fsutil::atomic_write(&p, text.as_bytes()).map_err(io)?;
        self.people.lock().expect("people cache").remove(&p);
        Ok(format!("assets/people/{name}.json"))
    }
}
