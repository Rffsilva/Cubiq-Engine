//! Real people from words, over MCP: a smooth jointed mesh with real
//! proportions, a face and hands, from one human base everybody shares.
//!
//! - `person_words`: every word and everything that can be changed.
//! - `person_look`: a person as a picture and measures, without saving.
//! - `person_write`: checks a person against real adults and saves them.
//! - `person_save`, `person_file`: a dressed person, for a rig to draw.

use rmcp::handler::server::common::schema_for_output;
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;
use voxel_api::people::Person;
use voxel_api::render::Image;
use voxel_api::{ApiError, ApiResult, ErrorCode};
use voxel_clay::draw::{Picture, View, draw};
use voxel_clay::field::Paint;
use voxel_clay::{Mesh, Style};
use voxel_human::{Check, Figure, changes, check, parse, person::SHORT};

use crate::render_tools::{image_result, rel, save};
use crate::tools::{DEFAULT_TIMEOUT, ToolError, VoxelServer};

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonWords {
    /// How to write a person, and every change with its range (Markdown).
    pub reference: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonLookArgs {
    /// The person in words (see person_words). Example: "woman athletic
    /// age=30 height=1.68 nose_width=-0.3".
    #[serde(default)]
    pub words: Option<String>,
    /// Or a saved person.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonWriteArgs {
    /// Name of the person (a-z, 0-9, '-', '_').
    pub name: String,
    /// The person in words (see person_words).
    pub words: String,
    /// Save even if real people are not built like this: for a giant's
    /// hands or a stylised figure.
    #[serde(default)]
    pub unreal: bool,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonMeasured {
    pub name: String,
    pub cm: f32,
    /// Share of the height, and the range of real adults.
    pub share: f32,
    pub low: f32,
    pub high: f32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonSeen {
    /// The person's words.
    pub words: String,
    /// Real people could look like this.
    pub real: bool,
    /// What is wrong, if anything.
    pub problems: Vec<String>,
    /// Metres.
    pub height: f32,
    pub heads_tall: f32,
    pub measures: Vec<PersonMeasured>,
    /// Whole body from the front and side, the face twice, a hand.
    pub picture: String,
    /// The saved mesh with its joints, relative to the project.
    pub file: Option<String>,
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonSaveArgs {
    /// Name of the person (a-z, 0-9, '-', '_').
    pub name: String,
    pub person: Person,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonSaved {
    /// Relative to the project.
    pub file: String,
    pub next: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PersonFileArgs {
    /// Left out: only the names.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PersonFile {
    /// Every dressed person of the project.
    pub names: Vec<String>,
    pub person: Option<Person>,
}

fn reference() -> String {
    let mut s = String::from(
        "# A person in words\n\n`man` or `woman`, then any of:\n\n\
         - `slim`, `athletic`, `strong`, `heavy`, `young`, `old`\n\
         - `age=18..90`, `height=1.3..2.3` (metres), `muscle=0..1`, `weight=0..1`, `proportions=0..1` (0.5 is average), `female=0..1`\n\
         - `african=0..1 asian=0..1 european=0..1`: how much of the face and build comes from where; left out, an even mix\n\
         - any change below, -1 to 1 (0 leaves it). Stay within 0.6 for a face people believe.\n\n\
         Everyday names: ",
    );
    s += &SHORT.iter().map(|k| format!("`{}`", k.0)).collect::<Vec<_>>().join(", ");
    s += ".\n\nEverything, by place (`+` only goes from 0 to 1):\n\n";
    let mut groups: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for (n, k) in changes() {
        let plus = if k.down.is_empty() { "+" } else { "" };
        groups.entry(&k.group).or_default().push(format!("{n}{plus}"));
    }
    for (g, l) in groups {
        s += &format!("- {g}: {}\n", l.join(", "));
    }
    s + "\nJoints: hips spine chest neck head jaw, and with _l or _r: eye collar arm arm_twist elbow elbow_twist hand, thumb thumb2 thumb3 (also index, middle, ring, little), leg knee foot toe. They are Kata's joints, so its movements fit.\n"
}

/// The person at rest, in plain colours, to be drawn.
fn still(f: &Figure) -> Mesh {
    let (at, normal) = f.posed(&f.pose(|_| glam::Quat::IDENTITY, glam::Vec3::ZERO));
    let mut m = Mesh {
        paint: vec![Paint::default(); at.len()],
        at,
        faces: vec![],
        part: vec![],
        crease: vec![],
    };
    for (n, p) in f.parts.iter().enumerate() {
        let rgb = match p.name.as_str() {
            "bare" => [0.80, 0.60, 0.48],
            "eye" => [0.90, 0.88, 0.85],
            "lashes" => [0.12, 0.09, 0.07],
            "tights" => [0.22, 0.26, 0.33],
            _ => continue,
        };
        for t in &p.levels[0] {
            for i in t.map(|i| i as usize) {
                let look = normal[i].x;
                let rgb = match p.name.as_str() {
                    "eye" if look > 0.97 => [0.05, 0.04, 0.04],
                    "eye" if look > 0.86 => [0.33, 0.22, 0.14],
                    _ => rgb,
                };
                m.paint[i] = Paint {
                    rgb: rgb.into(),
                    rough: 0.6,
                    metal: 0.0,
                    glow: 0.0,
                };
            }
            m.faces.push(*t);
            m.part.push(n as u32);
            m.crease.push(180.0);
        }
    }
    m
}

fn picture(f: &Figure) -> Image {
    let m = still(f);
    let to = f.pose(|_| glam::Quat::IDENTITY, glam::Vec3::ZERO);
    let joint = |n: &str| f.find(n).map_or(glam::Vec3::Y, |i| to[i].transform_point3(f.joints[i].bound));
    let around = |p: glam::Vec3, r: f32| Some((p - glam::Vec3::splat(r), p + glam::Vec3::splat(r)));
    let head = joint("head") + glam::Vec3::new(0.02, 0.05, 0.0);
    let hand = joint("middle_r");
    let mut out = Picture::new(1600, 480, [255; 3]);
    for (i, (yaw, pitch, frame)) in [
        (0.0, 6.0, None),
        (60.0, 6.0, None),
        (0.0, 2.0, around(head, 0.10)),
        (45.0, 2.0, around(head, 0.10)),
        (80.0, 4.0, around(hand, 0.085)),
    ]
    .into_iter()
    .enumerate()
    {
        let v = View {
            yaw,
            pitch,
            width: 320,
            height: 480,
            frame,
            ..View::default()
        };
        out.put(&draw(&m, &v, &Style::default()), i * 320, 0);
    }
    Image {
        width: out.width as u32,
        height: out.height as u32,
        rgba: out.rgb.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
    }
}

async fn away<R: Send + 'static>(f: impl FnOnce() -> ApiResult<R> + Send + 'static) -> ApiResult<R> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
}

fn build(words: &str) -> ApiResult<(Figure, Check)> {
    let p = parse(words).map_err(|e| ApiError::invalid("words", e).with_hint("person_words lists every word"))?;
    let f = Figure::new(&p);
    let c = check(&f);
    Ok((f, c))
}

fn seen(words: String, c: Check, picture: String, file: Option<String>, next: String) -> PersonSeen {
    PersonSeen {
        words,
        real: c.problems.is_empty(),
        problems: c.problems,
        height: c.height,
        heads_tall: c.heads,
        measures: c
            .measures
            .into_iter()
            .map(|m| PersonMeasured {
                name: m.name.into(),
                cm: m.metres * 100.0,
                share: m.share,
                low: m.low,
                high: m.high,
            })
            .collect(),
        picture,
        file,
        next,
    }
}

impl VoxelServer {
    async fn keep_person(&self, label: String, img: &Image) -> ApiResult<String> {
        let img = img.clone();
        self.session_call(move |s| {
            let p = save(&s.output_dir("renders")?, &label, &img)?;
            Ok(rel(&s.project_root()?, &p))
        })
        .await
    }
}

#[tool_router(router = people_router, vis = "pub(crate)")]
impl VoxelServer {
    #[tool(
        description = "How to write a real person in words for person_write: sex, age, build, height, origin, and about 190 changes of face, hands and body, each with its range. Read it once before making people.",
        annotations(read_only_hint = true)
    )]
    async fn person_words(&self) -> Result<Json<PersonWords>, ToolError> {
        Ok(Json(PersonWords { reference: reference() }))
    }

    #[tool(
        description = "See a realistic person made from words, without saving: the whole body, the face and a hand as a picture, and their measures against those of real adults, with what is wrong. Give words, or the name of a saved person. Example: {\"words\": \"woman athletic age=30 height=1.68 nose_width=-0.3 lips=0.2\"}.",
        annotations(read_only_hint = true),
        output_schema = schema_for_output::<PersonSeen>()
    )]
    async fn person_look(&self, Parameters(a): Parameters<PersonLookArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let words = match (a.words, a.name) {
                (Some(w), _) => w,
                (None, Some(n)) => {
                    self.session_call(move |s| {
                        voxel_project::validate_name("person", &n).map_err(|e| ApiError::from(e).with_field("name"))?;
                        let p = s.project_root()?.join("assets/people").join(format!("{n}.txt"));
                        std::fs::read_to_string(&p).map_err(|_| {
                            ApiError::new(ErrorCode::NotFound, format!("there is no person '{n}'"))
                                .with_field("name")
                                .with_hint("make one with person_write")
                        })
                    })
                    .await?
                }
                _ => return Err(ApiError::invalid("words", "give words, or the name of a saved person")),
            };
            let w = words.clone();
            let (c, img) = away(move || {
                let (f, c) = build(&w)?;
                Ok((c, picture(&f)))
            })
            .await?;
            let file = self.keep_person("person-look".into(), &img).await?;
            let next = if c.problems.is_empty() {
                "save it with person_write".to_string()
            } else {
                "make the changes it names smaller, then look again".to_string()
            };
            Ok((img, seen(words.trim().to_string(), c, file, None, next)))
        };
        let (img, data): (Image, PersonSeen) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }

    #[tool(
        description = "Make a realistic person from words (see person_words) and save them: assets/people/<name>.glb, a smooth mesh with a face, real hands with finger joints, skin weights on Kata's joints and coarser copies for distance; and <name>.txt, the words. Refuses a body real adults do not have (hands, head, limbs or feet of a wrong size, folded skin) and says which measure is off; `unreal: true` saves it all the same. Prefer this over sculpting a human in Clay. Example: {\"name\": \"akemi\", \"words\": \"woman athletic asian=1 age=30 height=1.68\"}.",
        annotations(destructive_hint = true, idempotent_hint = true),
        output_schema = schema_for_output::<PersonSeen>()
    )]
    async fn person_write(&self, Parameters(a): Parameters<PersonWriteArgs>) -> Result<CallToolResult, ToolError> {
        let go = async {
            let (words, unreal) = (a.words.clone(), a.unreal);
            let (c, img, glb) = away(move || {
                let (f, c) = build(&words)?;
                if !c.problems.is_empty() && !unreal {
                    return Err(
                        ApiError::invalid("words", format!("real people are not built like this: {}", c.problems.join("; ")))
                            .with_hint("make those changes smaller, or pass unreal: true if it is meant"),
                    );
                }
                Ok((c, picture(&f), voxel_human::glb::glb(&f, false, &[])))
            })
            .await?;
            let (name, words, over) = (a.name.clone(), a.words.trim().to_string(), a.overwrite);
            let kept = words.clone();
            let file = self
                .session_call(move |s| {
                    s.writable_check()?;
                    voxel_project::validate_name("person", &name).map_err(|e| ApiError::from(e).with_field("name"))?;
                    let root = s.project_root()?;
                    let dir = root.join("assets/people");
                    let p = dir.join(format!("{name}.glb"));
                    if p.exists() && !over {
                        return Err(ApiError::new(ErrorCode::AlreadyExists, format!("a person '{name}' already exists"))
                            .with_field("name")
                            .with_hint("pass overwrite: true to replace them"));
                    }
                    let io = |e: std::io::Error| ApiError::new(ErrorCode::Io, format!("{}: {e}", p.display()));
                    std::fs::create_dir_all(&dir).map_err(io)?;
                    std::fs::write(&p, glb).map_err(io)?;
                    std::fs::write(dir.join(format!("{name}.txt")), kept + "\n").map_err(io)?;
                    Ok(rel(&root, &p))
                })
                .await?;
            let picture = self.keep_person(format!("person-{}", a.name), &img).await?;
            let next = format!("look again with person_look {{\"name\": \"{}\"}}; the mesh is in {file}", a.name);
            Ok((img, seen(words, c, picture, Some(file), next)))
        };
        let (img, data): (Image, PersonSeen) = go.await.map_err(ToolError)?;
        image_result(&img, &data)
    }
    #[tool(
        description = "Save a dressed person for a game: assets/people/<name>.json with body (words, see person_words), skin, eyes, hair and clothes from the skin outward. A rig whose `smooth` is this name (rig_save) is drawn as this person, moved by the same clips, instead of its voxel parts. Replaces a person of the same name. Example: {\"name\": \"ronin\", \"person\": {\"body\": \"man athletic height=1.75\", \"hair\": \"topknot\", \"wear\": [{\"kind\": \"trousers\", \"colour\": \"#14141a\"}, {\"kind\": \"top\", \"colour\": \"#14141a\", \"neck\": \"crossed\"}]}}.",
        annotations(destructive_hint = true, idempotent_hint = true)
    )]
    async fn person_save(&self, ct: CancellationToken, Parameters(a): Parameters<PersonSaveArgs>) -> Result<Json<PersonSaved>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(PersonSaved {
                file: s.person_save(&a.name, &a.person)?,
                next: format!("put \"smooth\": \"{}\" in a rig with rig_save to see them in the game", a.name),
            })
        })
        .await
    }

    #[tool(
        description = "The project's dressed people (made with person_save): their names, and one of them in full to change and save again.",
        annotations(read_only_hint = true)
    )]
    async fn person_file(&self, ct: CancellationToken, Parameters(a): Parameters<PersonFileArgs>) -> Result<Json<PersonFile>, ToolError> {
        self.run(ct, DEFAULT_TIMEOUT, move |s, _, _| {
            Ok(PersonFile {
                names: s.person_list()?,
                person: a.name.map(|n| s.person_get(&n)).transpose()?.map(|p| (*p).clone()),
            })
        })
        .await
    }
}
