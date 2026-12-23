use crate::wire::Pos;
use anyhow::{Context, Result, anyhow, ensure};
use rhai::{AST, CallFnOptions, Dynamic, Engine, FuncArgs, Scope};
use std::cell::RefCell;
use std::{collections::BTreeMap, fs};

pub const BUILTINS: &[&str] = &[
    "help", "list", "plugins", "spawn", "pos", "blocks", "setblock", "home", "sethome", "version",
];

struct Plugin {
    name: String,
    ast: AST,
    hooks: Vec<String>,
    state: RefCell<Dynamic>,
}
pub struct Plugins {
    engine: Engine,
    list: Vec<Plugin>,
    commands: BTreeMap<String, usize>,
}
impl Plugins {
    pub fn load() -> Result<Self> {
        fs::create_dir_all("plugins")?;
        let mut engine = Engine::new();
        engine
            .set_max_operations(25_000)
            .set_max_call_levels(15)
            .set_max_string_size(4096)
            .set_max_array_size(256)
            .set_max_map_size(128);
        let mut paths = fs::read_dir("plugins")?
            .map(|e| e.map(|v| v.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();
        let mut commands = BTreeMap::new();
        let mut list = Vec::new();
        for path in paths {
            if path.extension().and_then(|e| e.to_str()) != Some("rhai") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            let src = fs::read_to_string(&path)?;
            ensure!(src.len() <= 65536, "plugin too large: {name}");
            let ast = engine.compile(&src).with_context(|| name.clone())?;
            let mut hooks = vec![];
            for f in ast.iter_functions() {
                let required = match f.name {
                    "on_join" | "on_quit" => 1,
                    "on_chat" => 2,
                    "on_block" | "on_change" => 5,
                    s if s.starts_with("cmd_") => {
                        let cmd = &s[4..];
                        ensure!(
                            !cmd.is_empty()
                                && cmd
                                    .chars()
                                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                                && !BUILTINS.contains(&cmd)
                                && commands.insert(cmd.to_string(), list.len()).is_none(),
                            "invalid or duplicate command {cmd}"
                        );
                        2
                    }
                    _ => continue,
                };
                ensure!(
                    f.params.len() == required,
                    "{name}: invalid parameters for {}",
                    f.name
                );
                hooks.push(f.name.to_string());
            }
            list.push(Plugin {
                name,
                ast,
                hooks,
                state: RefCell::new(Dynamic::from_map(rhai::Map::new())),
            });
        }
        Ok(Self {
            engine,
            list,
            commands,
        })
    }
    pub fn names(&self) -> String {
        self.list
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
    pub fn commands(&self) -> Vec<String> {
        BUILTINS
            .iter()
            .map(|s| s.to_string())
            .chain(self.commands.keys().cloned())
            .collect()
    }
    fn call<T: Clone + 'static>(&self, p: &Plugin, hook: &str, args: impl FuncArgs) -> Result<T> {
        let mut state = p.state.borrow_mut();
        let options = CallFnOptions::new().bind_this_ptr(&mut state);
        self.engine
            .call_fn_with_options::<T>(options, &mut Scope::new(), &p.ast, hook, args)
            .map_err(|e| anyhow!("{} / {hook}: {e}", p.name))
    }
    fn listeners(&self, hook: &'static str) -> impl Iterator<Item = &Plugin> {
        self.list
            .iter()
            .filter(move |p| p.hooks.iter().any(|h| h == hook))
    }
    pub fn command(&self, cmd: &str, name: &str, args: &str) -> Result<String> {
        let idx = *self
            .commands
            .get(cmd)
            .context("Unknown command. Try /help")?;
        self.call(
            &self.list[idx],
            &format!("cmd_{cmd}"),
            (name.to_string(), args.to_string()),
        )
    }
    pub fn notice(&self, hook: &'static str, name: &str) -> Vec<String> {
        self.listeners(hook)
            .filter_map(
                |p| match self.call::<String>(p, hook, (name.to_string(),)) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        eprintln!("{e}");
                        None
                    }
                },
            )
            .filter(|s| !s.is_empty())
            .collect()
    }
    pub fn chat(&self, name: &str, mut msg: String) -> Result<String> {
        for p in self.listeners("on_chat") {
            msg = self.call(p, "on_chat", (name.to_string(), msg))?;
            if msg.is_empty() {
                break;
            }
        }
        Ok(msg)
    }
    pub fn changed(&self, name: &str, [x, y, z]: Pos, block: &str) {
        for p in self.listeners("on_change") {
            if let Err(e) = self.call::<()>(
                p,
                "on_change",
                (
                    name.to_owned(),
                    x as i64,
                    y as i64,
                    z as i64,
                    block.to_owned(),
                ),
            ) {
                eprintln!("{e}");
            }
        }
    }
    pub fn permits(&self, name: &str, [x, y, z]: Pos, block: &str) -> Result<bool> {
        for p in self.listeners("on_block") {
            if !self.call::<bool>(
                p,
                "on_block",
                (
                    name.to_string(),
                    x as i64,
                    y as i64,
                    z as i64,
                    block.to_string(),
                ),
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn example_hooks() {
        let plugins = Plugins::load().unwrap();
        assert!(
            plugins
                .command("hello", "Mina", "")
                .unwrap()
                .contains("Mina")
        );
        assert_eq!(plugins.chat("Mina", "test".into()).unwrap(), "test");
        plugins.changed("Mina", [5, 4, 0], "stone");
        plugins.changed("Mina", [5, 4, 0], "air");
        assert_eq!(
            plugins.command("edits", "Mina", "").unwrap(),
            "Studio edits: 2"
        );
        assert!(!plugins.permits("Mina", [3, 120, 0], "stone").unwrap());
    }
}
