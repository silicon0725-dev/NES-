//! Shared external resources, keyed by the scene's stable resource slots.
use super::{read, HashMap, Path};
use nes_scene::{Material3D, ResId, ResourceTable};
#[derive(Default)]
pub struct Library {
    pub table: ResourceTable,
    entries: HashMap<ResId, Material3D>,
    pulses: HashMap<ResId, f32>,
}
impl Library {
    pub fn load(&mut self, base: &Path, file: &str) -> Result<ResId, String> {
        let path = base
            .join(file)
            .canonicalize()
            .map_err(|e| format!("{file}: {e}"))?;
        let rel = path
            .strip_prefix(base)
            .map_err(|_| "material must be inside scene directory")?;
        if !path.is_file() || rel.extension().and_then(|e| e.to_str()) != Some("mat3d") {
            return Err("expected .mat3d file".into());
        }
        let key = rel
            .to_str()
            .ok_or("invalid material path")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        if key.contains('\\') {
            return Err("invalid material path".into());
        }
        let id = Material3D::declare(&mut self.table, &key).map_err(|e| e.to_string())?;
        if let std::collections::hash_map::Entry::Vacant(entry) = self.entries.entry(id) {
            entry.insert(
                read(&path, 4096)?
                    .parse()
                    .map_err(|e| format!("{key}: {e}"))?,
            );
        }
        Ok(id)
    }
    pub fn pulse(&mut self, id: ResId, period: f32) -> Result<(), String> {
        if !period.is_finite() || period <= 0. || self.pulses.contains_key(&id) {
            return Err("expected one positive period per material".into());
        }
        self.pulses.insert(id, period);
        Ok(())
    }
    pub fn animated(&self) -> bool {
        !self.pulses.is_empty()
    }
    pub fn sample(&self, id: ResId, time: f32) -> Result<(Material3D, bool), String> {
        let mut mat = *self
            .entries
            .get(&id)
            .ok_or_else(|| format!("unresolved material {id}"))?;
        if let Some(&period) = self.pulses.get(&id) {
            let phase = std::f64::consts::TAU * f64::from(time) / f64::from(period);
            mat.emission *= (0.5 + 0.5 * phase.cos()) as f32;
            return Ok((mat, true));
        }
        Ok((mat, false))
    }
}
