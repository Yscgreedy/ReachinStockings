//! Opt-in, session-local CPU preview of ordered independent LOD0 garments.
//! Drop the cache at the end of a replay. No fitting between pieces.
use crate::{GeneratedMesh, generate_single_leg_assets, generate_stocking_assets};
use reachin_core::{
    Recipe,
    leg_override::{LegSide, SideEdits, SideState},
    product::ProductDocument,
    product_compiler::{Compilation, compile_product},
    wardrobe::{Piece, Scope},
    wardrobe_replay::Session,
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

#[derive(Default)]
pub struct PreviewCache {
    // Never use a digest as the equality authority for a cache hit. HashMap's
    // hash is only an index; keys compare the full canonical input bytes.
    meshes: HashMap<Vec<u8>, Arc<GeneratedMesh>>,
    last: Option<(CompositionKey, Arc<Frame>)>,
}

#[derive(PartialEq, Eq)]
struct CompositionKey {
    order: Vec<(String, bool)>,
    visible: Vec<(String, Vec<u8>)>,
}

struct PreparedMesh {
    id: String,
    recipe: Recipe,
    side: Option<LegSide>,
    key: Vec<u8>,
}

pub struct Frame {
    pub layers: Vec<(String, Arc<GeneratedMesh>)>,
    pub sha256: String,
}

pub struct Replay {
    pub frame: Arc<Frame>,
    pub composition_hit: bool,
    pub hits: Vec<String>,
    pub generated: Vec<String>,
}

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

// Native Pod bytes for same-host comparisons only. Include every GeneratedMesh field.
fn digest(layers: &[(String, Arc<GeneratedMesh>)]) -> String {
    let mut hash = Sha256::new();
    hash.update(b"wardrobe.preview.lod0.v1\0");
    for (id, mesh) in layers {
        field(&mut hash, id.as_bytes());
        field(&mut hash, mesh.name.as_bytes());
        field(&mut hash, bytemuck::cast_slice(&mesh.vertices));
        field(&mut hash, bytemuck::cast_slice(&mesh.quads));
        field(&mut hash, bytemuck::cast_slice(&mesh.indices));
        field(&mut hash, bytemuck::cast_slice(&mesh.squish_morph_deltas));
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn canonical_value(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted = map
                .into_iter()
                .map(|(key, value)| (key, canonical_value(value)))
                .collect::<BTreeMap<_, _>>();
            Value::Object(sorted.into_iter().collect())
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonical_value).collect()),
        scalar => scalar,
    }
}

fn canonical_bytes(value: &impl Serialize) -> Result<Vec<u8>, String> {
    let value = serde_json::to_value(value).map_err(|e| e.to_string())?;
    serde_json::to_vec(&canonical_value(value)).map_err(|e| e.to_string())
}

// The public legacy Recipe serialization intentionally omits import-only
// pose metadata and style defaults. A cache projection is not that wire
// format: include the actual values (including f32 signed zeros) so valid
// legacy inputs keep their behavior and never collide through omissions.
fn complete_recipe_projection(recipe: &Recipe) -> Result<Value, String> {
    let mut value = serde_json::to_value(recipe).map_err(|e| e.to_string())?;
    let pose = value
        .get_mut("pose")
        .and_then(Value::as_object_mut)
        .ok_or("missing preview recipe pose projection")?;
    pose.insert(
        "use_cc0_mannequin".into(),
        Value::Bool(recipe.pose.use_cc0_mannequin),
    );
    let style = value
        .get_mut("style")
        .and_then(Value::as_object_mut)
        .ok_or("missing preview recipe style projection")?;
    for (field, actual) in [
        ("macro_dof", recipe.style.macro_dof),
        ("bloom_strength", recipe.style.bloom_strength),
        ("flyaway_fuzz", recipe.style.flyaway_fuzz),
        ("env_hdri_rotation_deg", recipe.style.env_hdri_rotation_deg),
        ("env_hdri_exposure", recipe.style.env_hdri_exposure),
    ] {
        let actual = serde_json::to_value(actual).map_err(|e| e.to_string())?;
        if !actual.is_number() {
            return Err(format!("nonfinite preview recipe style field {field}"));
        }
        style.insert(field.into(), actual);
    }
    Ok(canonical_value(value))
}

fn supported_recipe(doc: &ProductDocument) -> Result<Recipe, String> {
    match compile_product(doc)? {
        Compilation::Legacy { recipe, .. } => Ok(*recipe),
        Compilation::Unsupported(report) => Err(format!(
            "preview requires a supported legacy Stocking with a bundled body: {:?}",
            report.diagnostics
        )),
    }
}

fn prepare(
    session: &Session,
    piece: &Piece,
    context: &ProductDocument,
) -> Result<PreparedMesh, String> {
    let w = session.wardrobe();
    let doc = w.template(&piece.product).ok_or("missing product")?;
    // The pinned source owns the shared body/pose/scene/export. A visible
    // template's saved body is provenance, not a second body to resolve.
    // Compile the exact effective input, not the unrelated saved body, and
    // do not bypass the compiler's garment/material/wear capability checks.
    let mut effective = doc.clone();
    effective.body.data = context.body.data.clone();
    effective.pose.data = context.pose.data.clone();
    effective.scene = context.scene.clone();
    effective.export = context.export.clone();
    let recipe = supported_recipe(&effective)?;
    if !recipe.uses_bundled_cc0() || !recipe.accessories.is_empty() {
        return Err("preview requires a bundled body and no accessories".into());
    }
    let legs = session.legs(&piece.id)?;
    let mut enabled = [piece.scope != Scope::Right, piece.scope != Scope::Left];
    for (index, side) in legs.input().sides.iter().enumerate() {
        let mut expected = SideEdits::inherit(side.side);
        expected.state = side.state;
        if *side != expected {
            return Err(format!(
                "sides[{index}]: preview supports only enabled/disabled edits"
            ));
        }
        enabled[index] &= side.state == SideState::Enabled;
    }
    let side = match enabled {
        [true, true] => None,
        [false, false] => return Err("no active side".into()),
        [true, false] => Some(LegSide::Left),
        [false, true] => Some(LegSide::Right),
    };
    // Confirm the actual recipe has an exact structural encoding before
    // using it as identity. A lossy/nonfinite recipe must never alias another
    // input. Signed zeros and ordered arrays are retained by the encoding.
    let recipe_projection = complete_recipe_projection(&recipe)?;
    let recipe_bytes = serde_json::to_vec(&recipe_projection).map_err(|e| e.to_string())?;
    let restored: Recipe = serde_json::from_slice(&recipe_bytes).map_err(|e| e.to_string())?;
    if recipe != restored
        || serde_json::to_vec(&complete_recipe_projection(&restored)?).map_err(|e| e.to_string())?
            != recipe_bytes
    {
        return Err("lossy preview recipe encoding".into());
    }
    // Preserve product/resource/revision invalidation, including legacy wear
    // revisions whose mesh bytes can be identical. Do not key on instance ID
    // or piece ID: copies of the exact same prepared design still share one
    // mesh. The actual recipe and effective side are independent equality
    // witnesses, not just dependency fingerprints from the command history.
    let key = canonical_bytes(&(
        "wardrobe.preview.prepared.mesh.v2",
        (
            &doc.product,
            &doc.material,
            &doc.knit,
            &doc.craft,
            &doc.rest_pattern,
            &doc.wear_state,
        ),
        (
            &context.body,
            &context.pose,
            &context.scene,
            &context.export,
        ),
        (piece.scope, &legs.input().sides, side),
        &recipe_projection,
    ))?;
    Ok(PreparedMesh {
        id: piece.id.clone(),
        recipe,
        side,
        key,
    })
}

fn generate(prepared: &PreparedMesh) -> Result<GeneratedMesh, String> {
    match prepared.side {
        None => Ok(generate_stocking_assets(&prepared.recipe).lod0),
        Some(side) => Ok(generate_single_leg_assets(&prepared.recipe, side)?.0.lod0),
    }
}

impl PreviewCache {
    /// Render the current command prefix. Hidden pieces never cause a mesh lookup.
    /// Validate every required effective input before consulting the cache;
    /// a failed render leaves both mesh entries and the last frame unchanged.
    pub fn render(&mut self, session: &Session) -> Result<Replay, String> {
        let w = session.wardrobe();
        let context = w.context();
        let visible: Vec<_> = w.inner_to_outer().filter(|piece| piece.visible).collect();
        if !visible.is_empty() {
            // Even a hidden context owns data needed by visible pieces.
            // Preserve the empty-visible wardrobe behavior: no input is
            // consumed, so there is no generation capability to check.
            supported_recipe(context).map_err(|e| format!("context_product: {e}"))?;
        }
        let prepared: Vec<_> = visible
            .into_iter()
            .map(|piece| {
                prepare(session, piece, context).map_err(|e| format!("pieces[{}]: {e}", piece.id))
            })
            .collect::<Result<_, _>>()?;
        let key = CompositionKey {
            order: w
                .inner_to_outer()
                .map(|piece| (piece.id.clone(), piece.visible))
                .collect(),
            visible: prepared
                .iter()
                .map(|p| (p.id.clone(), p.key.clone()))
                .collect(),
        };

        let mut layers = Vec::new();
        let mut hits = Vec::new();
        let mut generated = Vec::new();
        let mut staged = HashMap::new();
        for prepared in &prepared {
            let mesh = match self
                .meshes
                .get(&prepared.key)
                .or_else(|| staged.get(&prepared.key))
            {
                Some(mesh) => {
                    hits.push(prepared.id.clone());
                    Arc::clone(mesh)
                }
                None => {
                    let mesh =
                        generate(prepared).map_err(|e| format!("pieces[{}]: {e}", prepared.id))?;
                    generated.push(prepared.id.clone());
                    let mesh = Arc::new(mesh);
                    // The next visible instance can share this just-built
                    // mesh, but don't commit anything until all generation
                    // succeeds (single-leg topology can still refuse).
                    staged.insert(prepared.key.clone(), Arc::clone(&mesh));
                    mesh
                }
            };
            layers.push((prepared.id.clone(), mesh));
        }
        let composition_hit = self.last.as_ref().is_some_and(|(old, frame)| {
            *old == key
                && frame.layers.len() == layers.len()
                && frame
                    .layers
                    .iter()
                    .zip(&layers)
                    .all(|((old_id, old_mesh), (id, mesh))| {
                        old_id == id && Arc::ptr_eq(old_mesh, mesh)
                    })
        });
        // All fallible work has succeeded. Commit mesh entries and then the
        // exact ordered composition. Frame SHA remains a same-host receipt.
        self.meshes.extend(staged);
        if !composition_hit {
            self.last = Some((
                key,
                Arc::new(Frame {
                    sha256: digest(&layers),
                    layers,
                }),
            ));
        }
        Ok(Replay {
            frame: Arc::clone(&self.last.as_ref().unwrap().1),
            composition_hit,
            hits,
            generated,
        })
    }
}
