//! Wardrobe V1. Product documents are immutable templates. Only the ordered
//! instance IDs define layering, including temporarily hidden pieces.
use crate::{
    AccessoryAnchor, AccessoryItem, SymmetryMode,
    product::{AssetRef, Craft, ProductDocument},
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    marker::PhantomData,
};

pub const WARDROBE_VERSION: u32 = 1;

/// Anatomical coverage, independent of camera direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Both,
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub id: String,
    #[serde(deserialize_with = "deserialize_object")]
    pub product: AssetRef,
    pub scope: Scope,
    pub visible: bool,
}

/// Template-local accessory IDs are scoped to one live instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AttachmentId<'a> {
    pub piece: &'a str,
    pub accessory: &'a str,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    wardrobe_version: u32,
    #[serde(deserialize_with = "deserialize_object")]
    context_product: AssetRef,
    products: Vec<ProductDocument>,
    #[serde(deserialize_with = "deserialize_pieces")]
    pieces: Vec<Piece>,
    inner_to_outer: Vec<String>,
}

/// The private wire type keeps direct serde reads and edits equally strict.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Wardrobe(Document);

// Derived struct deserializers also accept positional sequences. Require the
// canonical object form at Wardrobe's record boundaries and forward the map
// without collecting it, so duplicate-field diagnostics are preserved.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        deserializer.deserialize_map(ObjectVisitor(PhantomData))
    }
}

pub(crate) fn deserialize_object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Object::<T>::deserialize(deserializer).map(|object| object.0)
}

fn deserialize_pieces<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Piece>, D::Error> {
    Vec::<Object<Piece>>::deserialize(deserializer)
        .map(|pieces| pieces.into_iter().map(|piece| piece.0).collect())
}

impl<'de> Deserialize<'de> for Wardrobe {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let document: Document = deserialize_object(deserializer)?;
        Self::try_from(document).map_err(D::Error::custom)
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn accessories(doc: &ProductDocument) -> &[AccessoryItem] {
    match &doc.craft.data {
        Craft::Legacy { accessories } => accessories,
        Craft::SeamedToe {} => &[],
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttachmentScope {
    Left,
    Right,
    Bilateral,
    Waist,
}

impl AttachmentScope {
    fn for_piece(coverage: Scope, symmetry: SymmetryMode) -> Option<Self> {
        match (coverage, symmetry) {
            (Scope::Left, SymmetryMode::RightOnly)
            | (Scope::Right, SymmetryMode::LeftOnly)
            | (Scope::Left | Scope::Right, SymmetryMode::WaistGlobal) => None,
            (_, SymmetryMode::LeftOnly) | (Scope::Left, SymmetryMode::BothMirrored) => {
                Some(Self::Left)
            }
            (_, SymmetryMode::RightOnly) | (Scope::Right, SymmetryMode::BothMirrored) => {
                Some(Self::Right)
            }
            (Scope::Both, SymmetryMode::BothMirrored) => Some(Self::Bilateral),
            (Scope::Both, SymmetryMode::WaistGlobal) => Some(Self::Waist),
        }
    }

    fn can_attach_to(self, parent: Self) -> bool {
        // Socket lookup tries the same side or falls back to a global parent.
        // A waist child never looks up a left or right socket.
        match parent {
            Self::Waist => true,
            Self::Bilateral => self != Self::Waist,
            Self::Left | Self::Right => self == parent,
        }
    }
}

fn validate_attachments(doc: &ProductDocument, coverage: Scope) -> Result<(), String> {
    let mut nodes = BTreeMap::new();
    for item in accessories(doc) {
        let id = item.id.as_str();
        let scope = AttachmentScope::for_piece(coverage, item.symmetry)
            .ok_or_else(|| format!("accessory {id} conflicts with piece scope"))?;
        let parent = match &item.anchor {
            AccessoryAnchor::AttachTo { parent_id, .. } => Some(parent_id.as_str()),
            _ => None,
        };
        if !valid_id(id) || nodes.insert(id, (scope, parent)).is_some() {
            return Err(format!("invalid or duplicate accessory id {id:?}"));
        }
    }
    let mut done = HashSet::new();
    for &start in nodes.keys() {
        let mut path = HashSet::new();
        let mut current = start;
        while !done.contains(current) {
            if !path.insert(current) {
                return Err(format!("accessory cycle at {current}"));
            }
            let (scope, Some(parent)) = nodes[current] else {
                break;
            };
            let Some(&(parent_scope, _)) = nodes.get(parent) else {
                return Err(format!("accessory {current} missing parent {parent}"));
            };
            if !scope.can_attach_to(parent_scope) {
                return Err(format!(
                    "accessory {current} conflicts with parent scope {parent}"
                ));
            }
            current = parent;
        }
        done.extend(path);
    }
    Ok(())
}

impl TryFrom<Document> for Wardrobe {
    type Error = String;
    fn try_from(doc: Document) -> Result<Self, String> {
        if doc.wardrobe_version != WARDROBE_VERSION {
            return Err(format!(
                "unsupported wardrobe_version {}",
                doc.wardrobe_version
            ));
        }
        let mut products = HashMap::new();
        for (i, product) in doc.products.iter().enumerate() {
            product
                .validate()
                .and_then(|_| validate_attachments(product, Scope::Both))
                .map_err(|e| format!("products[{i}]: {e}"))?;
            let id = product.product.key.id.as_str();
            if products.insert(id, product).is_some() {
                return Err(format!("products[{i}] duplicate product id {id}"));
            }
        }
        let resolve = |key: &AssetRef| {
            products
                .get(key.id.as_str())
                .filter(|p| p.product.key == *key)
        };
        if resolve(&doc.context_product).is_none() {
            return Err(format!(
                "unresolved context_product {:?}",
                doc.context_product
            ));
        }
        let mut ids = HashSet::new();
        for (i, piece) in doc.pieces.iter().enumerate() {
            let id = piece.id.as_str();
            if !valid_id(id) || products.contains_key(id) || !ids.insert(id) {
                return Err(format!("pieces[{i}] invalid or duplicate piece id {id:?}"));
            }
            let template = resolve(&piece.product)
                .ok_or_else(|| format!("pieces[{i}].product unresolved {:?}", piece.product))?;
            if piece.scope != Scope::Both {
                validate_attachments(template, piece.scope)
                    .map_err(|e| format!("pieces[{i}] {id}: {e}"))?;
            }
        }
        for (i, id) in doc.inner_to_outer.iter().enumerate() {
            if !ids.remove(id.as_str()) {
                return Err(format!(
                    "inner_to_outer[{i}] duplicate or unresolved piece {id}"
                ));
            }
        }
        if let Some(missing) = ids.iter().min() {
            return Err(format!("inner_to_outer missing piece {missing}"));
        }
        Ok(Self(doc))
    }
}

impl Document {
    fn piece_mut(&mut self, id: &str) -> Result<&mut Piece, String> {
        self.pieces
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("unknown piece {id}"))
    }

    fn append(&mut self, piece: Piece) {
        self.inner_to_outer.push(piece.id.clone());
        self.pieces.push(piece);
    }
}

impl Wardrobe {
    /// One pinned source owns the shared body, pose, scene and export defaults.
    /// It remains available even when the last live piece is removed.
    pub fn new(template: ProductDocument, id: &str, scope: Scope) -> Result<Self, String> {
        // A caller can construct invalid or lossy legacy fields directly in Rust.
        template.to_json_pretty()?;
        let product = template.product.key.clone();
        let mut doc = Document {
            wardrobe_version: WARDROBE_VERSION,
            context_product: product.clone(),
            products: vec![template],
            pieces: Vec::new(),
            inner_to_outer: Vec::new(),
        };
        doc.append(Piece {
            id: id.into(),
            product,
            scope,
            visible: true,
        });
        doc.try_into()
    }

    /// Explicit opt-in import. Existing Recipe readers and exporters are unchanged.
    pub fn migrate_json(namespace: &str, json: &str) -> Result<Self, String> {
        let template = ProductDocument::migrate_json(namespace, json)?;
        Self::new(template, &format!("{namespace}/piece"), Scope::Both)
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    pub fn to_json_pretty(&self) -> Result<String, String> {
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if Self::from_json(&json)? != *self {
            return Err("lossy wardrobe serialization".into());
        }
        Ok(json)
    }

    pub fn context(&self) -> &ProductDocument {
        self.template(&self.0.context_product)
            .expect("validated context_product")
    }

    pub(crate) fn has_only_context_product(&self) -> bool {
        self.0.products.len() == 1
    }

    pub fn template(&self, key: &AssetRef) -> Option<&ProductDocument> {
        self.0.products.iter().find(|p| p.product.key == *key)
    }

    pub fn piece(&self, id: &str) -> Option<&Piece> {
        self.0.pieces.iter().find(|p| p.id == id)
    }

    pub fn inner_to_outer(&self) -> impl Iterator<Item = &Piece> {
        self.0
            .inner_to_outer
            .iter()
            .map(|id| self.piece(id).expect("validated piece order"))
    }

    pub fn attachment(&self, id: AttachmentId<'_>) -> Option<&AccessoryItem> {
        let piece = self.piece(id.piece)?;
        accessories(self.template(&piece.product)?)
            .iter()
            .find(|item| item.id == id.accessory)
    }

    fn edit(
        &mut self,
        change: impl FnOnce(&mut Document) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut next = self.0.clone();
        change(&mut next)?;
        *self = next.try_into()?;
        Ok(())
    }

    /// Append outside all existing pieces. Equal templates share one catalog entry.
    pub fn add(&mut self, template: ProductDocument, id: &str, scope: Scope) -> Result<(), String> {
        self.edit(|d| {
            let product = template.product.key.clone();
            if !d.products.contains(&template) {
                template.to_json_pretty()?;
                d.products.push(template);
            }
            d.append(Piece {
                id: id.into(),
                product,
                scope,
                visible: true,
            });
            Ok(())
        })
    }

    pub fn copy(&mut self, source: &str, new_id: &str) -> Result<(), String> {
        self.edit(|d| {
            let mut piece = d.piece_mut(source)?.clone();
            piece.id = new_id.into();
            d.append(piece);
            Ok(())
        })
    }

    pub fn reorder(&mut self, inner_to_outer: Vec<String>) -> Result<(), String> {
        self.edit(|d| {
            d.inner_to_outer = inner_to_outer;
            Ok(())
        })
    }

    pub fn set_visible(&mut self, id: &str, visible: bool) -> Result<(), String> {
        self.edit(|d| {
            d.piece_mut(id)?.visible = visible;
            Ok(())
        })
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        self.edit(|d| {
            let key = d.piece_mut(id)?.product.clone();
            d.pieces.retain(|p| p.id != id);
            d.inner_to_outer.retain(|entry| entry != id);
            if key != d.context_product && !d.pieces.iter().any(|p| p.product == key) {
                d.products.retain(|p| p.product.key != key);
            }
            Ok(())
        })
    }
}
