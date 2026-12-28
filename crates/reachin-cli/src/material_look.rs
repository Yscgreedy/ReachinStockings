//! Nominal, explicit edits to an existing recipe's two primary reflection controls.
//! No geometry, optical coverage, or host-specific material graph is edited here.

use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use reachin_core::{Recipe, SCHEMA_VERSION};
use serde::{
    Deserialize, Deserializer,
    de::{self, MapAccess, Visitor},
};
use serde_json::value::RawValue;

const ROUGHNESS: &str = "specular_roughness_override";
const WEIGHT: &str = "specular_weight_override";

// Only the two objects being edited need to be interpreted. Keeping their
// member values as raw JSON avoids rounding unknown numeric metadata or
// collapsing any nested opaque subtree during a Value roundtrip.
type Members = BTreeMap<String, Box<RawValue>>;

struct UniqueObject(Members);

impl<'de> Deserialize<'de> for UniqueObject {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;

        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = UniqueObject;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object with unique member names")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Self::Value, A::Error> {
                let mut members = Members::new();
                while let Some((key, value)) = access.next_entry::<String, Box<RawValue>>()? {
                    if members.contains_key(&key) {
                        return Err(de::Error::custom(format!("duplicate JSON member '{key}'")));
                    }
                    members.insert(key, value);
                }
                Ok(UniqueObject(members))
            }
        }

        deserializer.deserialize_map(ObjectVisitor)
    }
}

struct Profile {
    id: &'static str,
    roughness: f64,
    weight: f64,
}

const PROFILES: [Profile; 2] = [
    Profile {
        id: "soft-highlight-v1",
        roughness: 0.50,
        weight: 0.65,
    },
    Profile {
        id: "muted-highlight-v1",
        roughness: 0.53,
        weight: 0.36,
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Control {
    Keep,
    Auto,
    Explicit(f64),
}

impl Control {
    fn parse(flag: &str, text: &str) -> Result<Self, String> {
        if text == "auto" {
            return Ok(Self::Auto);
        }
        let value = text
            .parse::<f64>()
            .ok()
            .filter(|value| (0.0..=1.0).contains(value))
            .ok_or_else(|| format!("Invalid {flag} value '{text}' (expected 'auto' or 0..=1)"))?;
        Ok(Self::Explicit(value))
    }

    fn or_profile(self, value: f64) -> Self {
        if self == Self::Keep {
            Self::Explicit(value)
        } else {
            self
        }
    }

    fn apply(
        self,
        textile: &mut Members,
        key: &str,
        expected: &mut Option<f32>,
    ) -> Result<(), String> {
        match self {
            Self::Keep => {}
            Self::Auto => {
                textile.remove(key);
                *expected = None;
            }
            Self::Explicit(value) => {
                let encoded = serde_json::to_string(&value).map_err(|error| error.to_string())?;
                let raw = RawValue::from_string(encoded).map_err(|error| error.to_string())?;
                textile.insert(key.to_owned(), raw);
                *expected = Some(value as f32);
            }
        }
        Ok(())
    }
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") if args.len() == 1 => {
            println!("Nominal look-development controls (not measured textile calibration)");
            for profile in PROFILES {
                println!(
                    "{:<24} roughness={:.2}  specular-weight={:.2}",
                    profile.id, profile.roughness, profile.weight
                );
            }
            Ok(())
        }
        Some("apply") => apply(&args[1..]),
        _ => Err("Use material-look list or material-look apply".into()),
    }
}

fn apply(args: &[String]) -> Result<(), String> {
    let mut recipe = None;
    let mut out = None;
    let mut profile = None;
    let mut roughness = Control::Keep;
    let mut weight = Control::Keep;
    let mut seen = HashSet::new();
    for pair in args.chunks(2) {
        let [flag, value] = pair else {
            return Err("Missing material-look option value".into());
        };
        if value.starts_with("--") {
            return Err(format!("Missing value for {flag}"));
        }
        if !seen.insert(flag.as_str()) {
            return Err(format!("Duplicate material-look option {flag}"));
        }
        match flag.as_str() {
            "--recipe" => recipe = Some(PathBuf::from(value)),
            "--out" => out = Some(PathBuf::from(value)),
            "--profile" => {
                profile = Some(PROFILES.iter().find(|entry| entry.id == value).ok_or_else(
                    || format!("Unknown material-look profile '{value}'; use material-look list"),
                )?)
            }
            "--specular-roughness" => roughness = Control::parse(flag, value)?,
            "--specular-weight" => weight = Control::parse(flag, value)?,
            _ => return Err(format!("Unknown material-look option {flag}")),
        }
    }
    if let Some(profile) = profile {
        roughness = roughness.or_profile(profile.roughness);
        weight = weight.or_profile(profile.weight);
    }
    if roughness == Control::Keep && weight == Control::Keep {
        return Err("Specify --profile or at least one explicit specular control".into());
    }
    let source = recipe.ok_or("Missing --recipe <path.rsk.json>")?;
    let out = out.ok_or("Missing --out <new.rsk.json>")?;
    let original = fs::read_to_string(&source)
        .map_err(|error| format!("Cannot read recipe {}: {error}", source.display()))?;
    let result = edit_recipe(&original, roughness, weight)?;
    write_new(&out, &result)?;
    println!("Wrote nominal look recipe to {}", out.display());
    Ok(())
}

fn edit_recipe(original: &str, roughness: Control, weight: Control) -> Result<String, String> {
    // Reject ambiguity in the two edited object levels even if a legacy
    // typed-parser migration would otherwise accept duplicate members.
    let UniqueObject(mut authored) = serde_json::from_str::<UniqueObject>(original)
        .map_err(|error| format!("Invalid source recipe object: {error}"))?;
    let raw_textile = authored.get("textile").ok_or("Recipe textile is missing")?;
    let UniqueObject(mut textile) = serde_json::from_str::<UniqueObject>(raw_textile.get())
        .map_err(|error| format!("Invalid source textile object: {error}"))?;

    // The same typed parser as export validates the authored and edited
    // effective recipe. Unknown values and absent/default members have not
    // been normalized by the editor.
    let mut expected =
        Recipe::from_json(original).map_err(|error| format!("Invalid source recipe: {error}"))?;
    if expected.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "Unsupported recipe schema '{}'; expected {SCHEMA_VERSION}",
            expected.schema_version
        ));
    }
    roughness.apply(
        &mut textile,
        ROUGHNESS,
        &mut expected.textile.specular_roughness_override,
    )?;
    weight.apply(
        &mut textile,
        WEIGHT,
        &mut expected.textile.specular_weight_override,
    )?;
    let encoded_textile =
        serde_json::to_string_pretty(&textile).map_err(|error| error.to_string())?;
    authored.insert(
        "textile".to_owned(),
        RawValue::from_string(encoded_textile).map_err(|error| error.to_string())?,
    );
    let result = serde_json::to_string_pretty(&authored).map_err(|error| error.to_string())?;
    let decoded =
        Recipe::from_json(&result).map_err(|error| format!("Edited recipe is invalid: {error}"))?;
    if decoded != expected {
        return Err("Edited recipe changed effective values outside the requested controls".into());
    }
    Ok(result)
}

fn write_new(path: &Path, contents: &str) -> Result<(), String> {
    // Reserve only a new file; existing files, symlinks and directories are
    // never reused, even if they are empty. Validate before reserving it.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| {
            format!(
                "Cannot reserve new output recipe {}: {error}",
                path.display()
            )
        })?;
    file.write_all(contents.as_bytes())
        .and_then(|_| file.write_all(b"\n"))
        .map_err(|error| format!("Write failed in newly created {}: {error}", path.display()))
}
