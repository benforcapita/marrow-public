use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use eng_assets::{Content, Pack, ProjectPath, Publisher, Revision, Source};
use eng_brick::{GameManifest, LinkedRuntime};
use eng_scene::{ExpandedScene, TypeRegistry, expand_scene_from};
use serde_json::{Value, json};

use crate::EngineError;
use crate::assets::{Project, read_game};
use crate::dispatch::{expect_object, reject_unknown_keys};
use crate::project::StartScene;
use crate::recording::{Publication, Recorded, RevisionHistory, SavedPack};

pub trait GameHost: Send {
    fn registry(&self) -> &TypeRegistry;
    fn build(
        &mut self,
        game: &GameManifest,
        content: Content,
        scene: Option<ExpandedScene>,
    ) -> Result<LinkedRuntime, EngineError>;
    fn forget_uploads(&mut self) -> Result<(), EngineError>;
}

pub(crate) fn restart_flag(params: &Value) -> Result<bool, EngineError> {
    const CODE: &str = "reload.invalid_args";
    const HINT: &str = "Pass {} or {\"restart\":true}.";
    let args = expect_object(params, CODE, HINT)?;
    reject_unknown_keys(args, &["restart"], CODE, HINT)?;
    match args.get("restart") {
        None => Ok(false),
        Some(Value::Bool(flag)) => Ok(*flag),
        Some(_) => Err(EngineError::usage(
            CODE,
            "The restart flag must be a boolean.",
            HINT,
        )),
    }
}

pub(crate) fn no_game() -> EngineError {
    EngineError::project(
        "reload.no_game",
        "This session has no game with reloadable content.",
        "Connect to a game started with Recorded::hosted.",
    )
}

struct World {
    publisher: Publisher,
    paths: BTreeSet<ProjectPath>,
    history: RevisionHistory,
    pending: VecDeque<Publication>,
}

impl World {
    fn build(
        host: &mut dyn GameHost,
        game: &GameManifest,
        revision: &Revision,
    ) -> Result<(Self, LinkedRuntime), EngineError> {
        let (world, content, scene) = Self::prepare(host.registry(), game, revision)?;
        Ok((world, host.build(game, content, scene)?))
    }

    fn prepare(
        registry: &TypeRegistry,
        game: &GameManifest,
        revision: &Revision,
    ) -> Result<(Self, Content, Option<ExpandedScene>), EngineError> {
        let mut files = StartScene {
            revision,
            paths: BTreeSet::from([ProjectPath::parse("game.toml")?]),
        };
        let scene = game
            .start_scene()
            .map(|path| {
                expand_scene_from(&mut files, path, Some(registry), |kind, id| {
                    revision
                        .dependencies()
                        .contains_key(&format!("{kind}:{id}"))
                })
            })
            .transpose()?;
        let (content, publisher) = revision.share();
        let mut history = RevisionHistory::default();
        history.keep(revision, history.prepare(revision)?);
        history.publish(0, revision);
        Ok((
            Self {
                publisher,
                paths: files.paths,
                history,
                pending: VecDeque::new(),
            },
            content,
            scene,
        ))
    }

    fn restart_reasons(&self, current: &Revision, next: &Revision) -> Vec<String> {
        let mut reasons: Vec<_> = self
            .paths
            .iter()
            .filter(|path| current.files().get(path) != next.files().get(path))
            .map(|path| format!("{} changed", path.as_str()))
            .collect();
        if let Some(removed) = next.items().first_removed_from(current.items()) {
            reasons.push(format!("Removed {} {}", removed.kind, removed.id));
        }
        reasons
    }
}

pub(crate) struct Hosted {
    host: Box<dyn GameHost>,
    source: Box<dyn Source>,
    world: World,
    pub(crate) published: Project,
    staged: Option<(u64, Project, SavedPack)>,
    rejected: Option<EngineError>,
}

impl Recorded {
    pub fn hosted(
        mut host: Box<dyn GameHost>,
        source: Box<dyn Source>,
    ) -> Result<Self, EngineError> {
        let (snapshot, game) = read_game(&*source)?;
        let published = Project::load(snapshot, &game, Some(host.registry()))?;
        let (world, runtime) = World::build(&mut *host, &game, &published.revision)?;
        let mut recorded = Self::new(runtime);
        recorded.hosted = Some(Box::new(Hosted {
            host,
            source,
            world,
            published,
            staged: None,
            rejected: None,
        }));
        Ok(recorded)
    }

    pub fn reload(&mut self, restart: bool) -> Result<Value, EngineError> {
        let tick = self.runtime().tick().0;
        let stop_reason = self.stop_reason();
        let hosted = self.hosted.as_mut().ok_or_else(no_game)?;
        let result = hosted.reload(restart, tick, stop_reason);
        hosted.rejected = result.as_ref().err().cloned();
        let (answer, replacement) = result?;
        if let Some(runtime) = replacement {
            self.replace_runtime(runtime);
        }
        Ok(answer)
    }

    fn replace_runtime(&mut self, runtime: LinkedRuntime) {
        let mut fresh = Self::new(runtime);
        fresh.hosted = self.hosted.take();
        *self = fresh;
    }

    pub(crate) fn rebuild_replay(
        &mut self,
        file: &Path,
        mut assets: VecDeque<Publication>,
        check: impl FnOnce(&LinkedRuntime) -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let invalid =
            |problem: String| crate::replay::broken(&file.display().to_string(), 1, problem);
        let hosted = self
            .hosted
            .as_mut()
            .ok_or_else(|| invalid("A game built in code cannot replay assets.".into()))?;
        let registry = hosted.host.registry();
        let first = assets
            .pop_front()
            .ok_or_else(|| invalid("Missing the initial revision.".into()))?;
        let pack = first.read(file)?;
        let (snapshot, game) = read_game(&pack)?;
        let published = Project::load(snapshot, &game, Some(registry))?;
        let (mut world, content, scene) = World::prepare(registry, &game, &published.revision)?;
        let mut previous = None;
        for entry in assets {
            let project = Project::open(&entry.read(file)?, Some(registry))
                .map_err(|cause| invalid(cause.message))?;
            let current = previous.as_ref().unwrap_or(&published.revision);
            let next = &project.revision;
            let reasons = world.restart_reasons(current, next);
            if !reasons.is_empty() {
                return Err(invalid(format!(
                    "Cannot publish at tick {}: {}",
                    entry.from,
                    reasons.join(", ")
                )));
            }
            let saved = world
                .history
                .prepare(next)
                .map_err(|cause| invalid(cause.message))?;
            world.history.keep(next, saved);
            world.pending.push_back(entry);
            previous = Some(project.revision);
        }
        let runtime = hosted.host.build(&game, content, scene)?;
        check(&runtime)?;
        hosted.host.forget_uploads()?;
        hosted.world = world;
        hosted.published = published;
        hosted.staged = None;
        hosted.rejected = None;
        self.replace_runtime(runtime);
        Ok(())
    }
}

impl Hosted {
    pub(crate) fn replay_pending(&self) -> bool {
        !self.world.pending.is_empty()
    }

    pub(crate) fn cancel_replay(&mut self) {
        self.world.pending.clear();
        self.world.history.discard_unpublished();
    }

    pub(crate) fn history(&self) -> &RevisionHistory {
        &self.world.history
    }

    pub(crate) fn status(&self) -> Value {
        let staged = self
            .staged
            .as_ref()
            .map(|(tick, project, _)| json!({"digest":project.revision.digest(),"from_tick":tick}));
        json!({"published":self.published.revision.digest(),"staged":staged,"rejected":self.rejected})
    }

    fn reload(
        &mut self,
        restart: bool,
        tick: u64,
        stop_reason: Option<String>,
    ) -> Result<(Value, Option<LinkedRuntime>), EngineError> {
        if !restart && self.replay_pending() {
            return Err(EngineError::session_state(
                "reload.replay_pending",
                "A replay still has a revision to publish.",
                "Finish the replay or use reload --restart to discard it.",
            ));
        }
        let (snapshot, game) = read_game(&*self.source)?;
        let project = Project::load(snapshot, &game, Some(self.host.registry()))?;
        let current = &self.published.revision;
        let next = &project.revision;
        let mut answer = json!({"digest":next.digest(),"changed":changed(current,next)});
        if restart {
            let (world, runtime) = World::build(&mut *self.host, &game, next)?;
            self.host.forget_uploads()?;
            self.world = world;
            self.published = project;
            self.staged = None;
            answer["state"] = json!("restarted");
            answer["from_tick"] = json!(0);
            return Ok((answer, Some(runtime)));
        }
        if let Some(reason) = stop_reason {
            self.staged = None;
            answer["state"] = json!("restart_needed");
            answer["reasons"] = json!([reason]);
        } else if next.digest() == current.digest() {
            self.staged = None;
            answer["state"] = json!("unchanged");
        } else {
            let reasons = self.world.restart_reasons(current, next);
            if reasons.is_empty() {
                let pack = self.world.history.prepare(next)?;
                let from = tick + 1;
                answer["state"] = json!("staged");
                answer["from_tick"] = json!(from);
                self.staged = Some((from, project, pack));
            } else {
                self.staged = None;
                answer["state"] = json!("restart_needed");
                answer["reasons"] = json!(reasons);
            }
        }
        Ok((answer, None))
    }

    pub(crate) fn publish(&mut self, tick: u64) -> Result<(), EngineError> {
        let project =
            if let Some(entry) = self.world.pending.pop_front_if(|entry| entry.from == tick) {
                let pack = Pack::open(self.world.history.bytes(&entry.digest))?;
                Project::open(&pack, Some(self.host.registry()))?
            } else if let Some((_, project, pack)) = self.staged.take() {
                self.world.history.keep(&project.revision, pack);
                project
            } else {
                return Ok(());
            };
        self.world
            .publisher
            .publish(project.revision.shared_items())
            .map_err(|removed| {
                EngineError::project(
                    "asset.missing_reference",
                    format!("Lost {} {}.", removed.kind, removed.id),
                    "Restart the game with reload --restart.",
                )
            })?;
        self.world.history.publish(tick, &project.revision);
        self.published = project;
        self.host.forget_uploads()
    }
}

fn changed(before: &Revision, after: &Revision) -> Vec<Value> {
    let mut changes: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for revision in [before, after] {
        for path in revision.files().keys() {
            if before.files().get(path) != after.files().get(path)
                && let Some(links) = revision.dependencies().get(path.as_str())
            {
                for item in &links.used_by {
                    if item.contains(':') {
                        changes.entry(item).or_default().insert(path.as_str());
                    }
                }
            }
        }
        for (name, links) in revision.dependencies() {
            let Some((kind, id)) = name.split_once(':') else {
                continue;
            };
            let old = before.items();
            let new = after.items();
            let modified = match kind {
                "sprite" => old.sprite(id) != new.sprite(id),
                "map" => old.map(id) != new.map(id),
                "font" => old.font(id) != new.font(id),
                _ => {
                    before
                        .dependencies()
                        .get(name)
                        .and_then(|d| d.file.as_ref())
                        != after.dependencies().get(name).and_then(|d| d.file.as_ref())
                }
            };
            if modified {
                changes.entry(name).or_default().insert(
                    links
                        .file
                        .as_ref()
                        .map_or("assets.json", ProjectPath::as_str),
                );
            }
        }
    }
    changes
        .into_iter()
        .filter_map(|(name, files)| {
            let (kind, id) = name.split_once(':')?;
            let mut affects = BTreeSet::new();
            for revision in [before, after] {
                let mut pending = vec![name];
                let mut visited = BTreeSet::new();
                while let Some(user) = pending.pop() {
                    if visited.insert(user)
                        && let Some(links) = revision.dependencies().get(user)
                    {
                        pending.extend(links.used_by.iter().map(String::as_str));
                        if !user.contains(':') && !user.ends_with(".prefab.json") {
                            affects.insert(user);
                        }
                    }
                }
            }
            Some(json!({"kind":kind,"id":id,"files":files,"affects":affects}))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Request, SessionHandle};
    use eng_assets::Folder;
    use std::fs;

    struct Host(TypeRegistry);

    impl GameHost for Host {
        fn registry(&self) -> &TypeRegistry {
            &self.0
        }

        fn build(
            &mut self,
            game: &GameManifest,
            _: Content,
            _: Option<ExpandedScene>,
        ) -> Result<LinkedRuntime, EngineError> {
            Ok(eng_brick::link(game, &[])?.initialize()?)
        }

        fn forget_uploads(&mut self) -> Result<(), EngineError> {
            Ok(())
        }
    }

    #[test]
    fn a_full_history_keeps_the_staged_edit() -> Result<(), Box<dyn std::error::Error>> {
        let root =
            std::env::temp_dir().join(format!("marrow-reload-history-{}", std::process::id()));
        fs::create_dir(&root)?;
        fs::write(root.join("game.toml"), "[bricks]\n")?;
        let mut game = Recorded::hosted(
            Box::new(Host(TypeRegistry::new())),
            Box::new(Folder::new(&root)?),
        )?;
        let first = r#"{"schema_version":1}"#;
        let hosted = game.hosted.as_mut().ok_or("missing hosted game")?;
        hosted
            .world
            .history
            .simulate_remaining_bytes(first.len() as u64);
        let session = SessionHandle::start(game);
        let ask = |command| session.dispatch(&Request::new(command, json!({})));
        let manifest = root.join("assets.json");
        fs::write(&manifest, first)?;
        let staged = ask("reload")?;
        assert_eq!(staged["state"], "staged");

        fs::write(&manifest, r#"{"schema_version":1,"images":{}}"#)?;
        assert_eq!(
            ask("reload").map_err(|error| error.code),
            Err("reload.history_full".into())
        );
        ask("step")?;
        let published = ask("asset.list")?;
        session.shutdown()?;
        fs::remove_dir_all(root)?;
        assert_eq!(published["digest"], staged["digest"]);
        Ok(())
    }

    #[test]
    fn pr5_history_past_1_gib_is_refused() -> Result<(), Box<dyn std::error::Error>> {
        let root =
            std::env::temp_dir().join(format!("marrow-reload-past-1-gib-{}", std::process::id()));
        fs::create_dir(&root)?;
        let shared = [
            ("game.toml", "[bricks]\n"),
            (
                "crate.gltf",
                r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":72,"uri":"crate.bin"}],"bufferViews":[{"buffer":0,"byteLength":72,"byteStride":24}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},{"bufferView":0,"byteOffset":12,"componentType":5126,"count":3,"type":"VEC3"}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}]}"#,
            ),
            (
                "assets.json",
                r#"{"schema_version":1,"meshes":{"crate":"crate.gltf"}}"#,
            ),
        ];
        for (name, text) in shared {
            fs::write(root.join(name), text)?;
        }
        let triangle = [
            0.0_f32, 0., 0., 0., 0., 1., 1., 0., 0., 0., 0., 1., 0., 1., 0., 0., 0., 1.,
        ]
        .map(f32::to_le_bytes)
        .concat();
        let edit = |tag: u8| {
            fs::write(
                root.join("crate.bin"),
                [triangle.as_slice(), &[tag; 148]].concat(),
            )
        };
        edit(1)?;
        let mut game = Recorded::hosted(
            Box::new(Host(TypeRegistry::new())),
            Box::new(Folder::new(&root)?),
        )?;
        for tag in 2..=4 {
            edit(tag)?;
            game.reload(false)?;
            game.step()?;
        }
        let shared_bytes: usize = shared.iter().map(|(_, text)| text.len()).sum();
        let five_revisions = (shared_bytes + 5 * 220) as u64;
        let keep_more = |game: &mut Recorded, bytes| {
            let hosted = game.hosted.as_mut().ok_or("missing hosted game")?;
            hosted.world.history.simulate_more_kept_bytes(bytes);
            Ok::<_, &str>(())
        };
        keep_more(&mut game, (1 << 30) - five_revisions)?;
        edit(5)?;
        let at_limit = game.reload(false);
        keep_more(&mut game, 1)?;
        let past_limit = game.reload(false);
        fs::remove_dir_all(root)?;
        assert_eq!(at_limit?["state"], "staged");
        let error = past_limit
            .err()
            .ok_or("accepted a fifth revision past 1 GiB")?;
        assert_eq!(error.code, "reload.history_full");
        Ok(())
    }
}
