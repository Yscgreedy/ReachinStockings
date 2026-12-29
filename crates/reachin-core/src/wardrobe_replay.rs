//! Versioned edit history. The derived wardrobe and cache keys are never trusted from disk.
use crate::{
    leg_override::{EditCommand, Field, LegOverrides},
    product::ProductDocument,
    product_compiler::{compile_product, fingerprint},
    wardrobe::{Scope, Wardrobe, deserialize_object},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Add {
        id: String,
        template: Box<ProductDocument>,
        scope: Scope,
    },
    Copy {
        source: String,
        id: String,
    },
    Remove {
        id: String,
    },
    Visibility {
        id: String,
        visible: bool,
    },
    Reorder {
        inner_to_outer: Vec<String>,
    },
    ImportLegs {
        snapshot: Box<LegOverrides>,
    },
    Leg {
        id: String,
        edit: Box<EditCommand>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    wardrobe_replay_version: u32,
    initial: Wardrobe,
    #[serde(deserialize_with = "read_commands")]
    commands: Vec<Command>,
}

// Keep the command index on wire errors too. Decode directly so duplicate
// object fields are not lost through a serde_json::Value intermediary.
fn read_commands<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Command>, D::Error> {
    struct Commands;
    impl<'de> serde::de::Visitor<'de> for Commands {
        type Value = Vec<Command>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a commands array")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut commands = Vec::new();
            while let Some(cmd) = seq.next_element().map_err(|e| {
                serde::de::Error::custom(format!("commands[{}]: {e}", commands.len()))
            })? {
                commands.push(cmd);
            }
            Ok(commands)
        }
    }
    d.deserialize_seq(Commands)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PieceKeys {
    pub product: String,
    pub wear: String,
    pub sides: [String; 2],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct CacheKeys {
    pub shared_body_pose: String,
    pub pieces: BTreeMap<String, PieceKeys>,
    pub composition: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    history: History,
    current: Wardrobe,
    overrides: BTreeMap<String, LegOverrides>,
}
impl Session {
    pub fn new(initial: Wardrobe) -> Self {
        Self {
            history: History {
                wardrobe_replay_version: 1,
                initial: initial.clone(),
                commands: vec![],
            },
            current: initial,
            overrides: BTreeMap::new(),
        }
    }
    /// Borrow the validated starting wardrobe and ordered commands for stepwise playback.
    pub fn replay_inputs(&self) -> (&Wardrobe, &[Command]) {
        (&self.history.initial, &self.history.commands)
    }
    pub fn wardrobe(&self) -> &Wardrobe {
        &self.current
    }
    pub fn legs(&self, id: &str) -> Result<LegOverrides, String> {
        match self.overrides.get(id) {
            Some(o) => Ok(o.clone()),
            None => LegOverrides::new(&self.current, id),
        }
    }
    pub fn from_json(json: &str) -> Result<Self, String> {
        Self::from_json_with_command_limit(json, usize::MAX)
    }
    /// Bound the number of edits before applying any of them. Callers reading
    /// untrusted files should also bound the encoded input size before parsing.
    pub fn from_json_with_command_limit(json: &str, limit: usize) -> Result<Self, String> {
        let mut deserializer = serde_json::Deserializer::from_str(json);
        let h: History = deserialize_object(&mut deserializer).map_err(|e| e.to_string())?;
        deserializer.end().map_err(|e| e.to_string())?;
        if h.wardrobe_replay_version != 1 {
            return Err("unsupported wardrobe_replay_version".into());
        }
        if h.commands.len() > limit {
            return Err(format!("history exceeds {limit} commands"));
        }
        let mut session = Self::new(h.initial);
        for cmd in h.commands {
            session.apply(cmd)?;
        }
        Ok(session)
    }
    pub fn to_json_pretty(&self) -> Result<String, String> {
        let s = serde_json::to_string_pretty(&self.history).map_err(|e| e.to_string())?;
        if Self::from_json(&s)? != *self {
            return Err("lossy wardrobe history".into());
        }
        Ok(s)
    }
    pub fn apply(&mut self, cmd: Command) -> Result<(), String> {
        // A removed identity may still be referenced by old wear snapshots.
        if let Command::Add { id, .. } | Command::Copy { id, .. } = &cmd
            && self
                .history
                .commands
                .iter()
                .any(|previous| matches!(previous,Command::Remove{id:removed} if removed==id))
        {
            return Err(format!(
                "commands[{}].id: retired piece {id}",
                self.history.commands.len()
            ));
        }
        let mut w = self.current.clone();
        let mut legs = self.overrides.clone();
        let mut change = || -> Result<(), String> {
            match &cmd {
                Command::Add {
                    id,
                    template,
                    scope,
                } => w.add(*template.clone(), id, *scope)?,
                Command::Copy { source, id } => {
                    w.copy(source, id)?;
                    if let Some(original) = legs.get(source) {
                        let mut input = original.input().clone();
                        input.piece_id = id.clone();
                        legs.insert(id.clone(), input.try_into()?);
                    }
                }
                Command::Remove { id } => {
                    w.remove(id)?;
                    legs.remove(id);
                }
                Command::Visibility { id, visible } => w.set_visible(id, *visible)?,
                Command::Reorder { inner_to_outer } => w.reorder(inner_to_outer.clone())?,
                Command::ImportLegs { snapshot } => {
                    snapshot.resolve(&w)?;
                    let id = &snapshot.input().piece_id;
                    if **snapshot == LegOverrides::new(&w, id)? {
                        legs.remove(id);
                    } else {
                        legs.insert(id.clone(), *snapshot.clone());
                    }
                }
                Command::Leg { id, edit } => {
                    let next = self.legs(id)?.apply(&w, edit)?;
                    if next == LegOverrides::new(&w, id)? {
                        legs.remove(id);
                    } else {
                        legs.insert(id.clone(), next);
                    }
                }
            }
            for (id, o) in &legs {
                o.resolve(&w).map_err(|e| format!("overrides[{id}]: {e}"))?;
            }
            Ok(())
        };
        change().map_err(|e| format!("commands[{}]: {e}", self.history.commands.len()))?;
        self.current = w;
        self.overrides = legs;
        self.history.commands.push(cmd);
        Ok(())
    }
    pub fn cache_keys(&self) -> Result<CacheKeys, String> {
        let ctx = self.current.context();
        let shared_body_pose = fingerprint("wardrobe.v1.body_pose", &(&ctx.body, &ctx.pose))?;
        let mut pieces = BTreeMap::new();
        let mut order = vec![];
        for p in self.current.inner_to_outer() {
            let doc = self.current.template(&p.product).ok_or("missing product")?;
            let product = compile_product(doc)?
                .report()
                .dependencies
                .product_definition
                .clone();
            let wear = fingerprint("wardrobe.v1.wear", &doc.wear_state)?;
            let legs = self.legs(&p.id)?;
            let side_key = |index: usize| {
                let side = &legs.input().sides[index];
                // Legacy dye lives on Knit while compatibility checks both
                // projections, including for hidden catalog donors.
                let donors = [&side.material, &side.knit].map(|field| match field {
                    Field::Override { value } => self.current.template(&value.product),
                    _ => None,
                });
                fingerprint(
                    "wardrobe.v1.side",
                    &(
                        &shared_body_pose,
                        &product,
                        &wear,
                        p.scope,
                        side,
                        donors[0].map(|d| (&d.material, &d.knit)),
                        donors[1].map(|d| (&d.material, &d.knit)),
                    ),
                )
            };
            let sides = [side_key(0)?, side_key(1)?];
            order.push((&p.id, p.visible));
            pieces.insert(
                p.id.clone(),
                PieceKeys {
                    product,
                    wear,
                    sides,
                },
            );
        }
        Ok(CacheKeys {
            shared_body_pose,
            pieces,
            composition: fingerprint("wardrobe.v1.order", &order)?,
        })
    }
    /// Export a standalone design only. A Recipe cannot store a product catalog or edit history.
    pub fn single_recipe_json(&self) -> Result<String, String> {
        let mut pieces = self.current.inner_to_outer();
        let p = pieces.next().ok_or("empty wardrobe")?;
        let ctx = self.current.context();
        if pieces.next().is_some()
            || !p.visible
            || p.scope != Scope::Both
            || p.product != ctx.product.key
            || !self.current.has_only_context_product()
            || !self.overrides.is_empty()
        {
            return Err("legacy Recipe cannot represent this wardrobe".into());
        }
        ctx.to_recipe_json()
    }
}
