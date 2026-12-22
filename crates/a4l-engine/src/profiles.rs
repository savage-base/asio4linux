//! Profile persistence, built-in templates, import/export.

use crate::config::EngineConfig;
use crate::device::{BackendKind, AudioDevice, DeviceList};
use crate::paths;
use crate::profile::{Profile, ProfileFile, PROFILE_FORMAT, PROFILE_FORMAT_VERSION};
use crate::routing::{
    physical_input_id, physical_output_id, virtual_input_id, virtual_output_id, RouteConnection,
    VirtualDevice, VirtualKind,
};
use crate::routing::{find_default_input, find_default_output};
use crate::telemetry::now_rfc3339;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn route(source: String, destination: String, gain_db: f32) -> RouteConnection {
    RouteConnection { source, destination, gain_db, enabled: true }
}

fn vdev(id: &str, name: &str, kind: VirtualKind, channels: u32) -> VirtualDevice {
    VirtualDevice { id: id.to_string(), name: name.to_string(), kind, channels, enabled: true }
}

fn names(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn builtin_profile(id: &str, name: &str, description: &str, config: EngineConfig) -> Profile {
    let ts = now_rfc3339();
    Profile {
        id: format!("builtin:{id}"),
        name: name.to_string(),
        description: description.to_string(),
        builtin: true,
        created_at: ts.clone(),
        updated_at: ts,
        config,
    }
}

/// Pick a second physical playback device for a Master + Headphones layout.
/// Virtual nodes and HDMI outputs are de-prioritised; an onboard analog output
/// (typically the PC headphone jack) is preferred when available.
fn secondary_output<'a>(devices: &'a DeviceList, primary_id: &str) -> Option<&'a AudioDevice> {
    let mut candidates: Vec<&AudioDevice> = devices
        .devices
        .iter()
        .filter(|d| {
            d.backend == BackendKind::PipeWire
                && !d.is_virtual()
                && d.id != primary_id
                && d.output_channels > 0
                && d.status == crate::device::DeviceStatus::Available
        })
        .collect();
    candidates.sort_by_key(|d| {
        let lower = d.name.to_ascii_lowercase();
        let hdmi = d.kind == crate::device::DeviceKind::Hdmi
            || lower.contains("hdmi")
            || lower.contains("displayport");
        let onboard_first = if d.kind == crate::device::DeviceKind::Onboard { 0 } else { 1 };
        (hdmi, onboard_first)
    });
    candidates.into_iter().next()
}

/// Generate built-in profiles from templates using currently available
/// devices as sensible defaults. Users can apply, export or duplicate them;
/// custom changes are stored as separate user profiles.
pub fn builtin_profiles(devices: &DeviceList) -> Vec<Profile> {
    let default_out: Option<&AudioDevice> = find_default_output(devices);
    let default_in: Option<&AudioDevice> = find_default_input(devices);
    let out_id = default_out.map(|d| d.id.clone());
    let in_id = default_in.map(|d| d.id.clone());
    let out_ch = default_out.map(|d| d.output_channels).unwrap_or(0);
    let in_ch = default_in.map(|d| d.input_channels).unwrap_or(0);
    let mut out = Vec::new();

    // 1. General Desktop Audio ------------------------------------------------
    {
        let mut cfg = EngineConfig::default();
        cfg.backend = BackendKind::PipeWire;
        cfg.sample_rate = 48_000;
        cfg.buffer_frames = 256;
        cfg.virtual_devices = vec![
            vdev("desktop_playback", "Desktop Playback", VirtualKind::Input, 2),
            vdev("desktop_recording", "Desktop Recording", VirtualKind::Output, 2),
        ];
        if let Some(o) = &out_id {
            cfg.output_devices = vec![o.clone()];
            cfg.routing.connections.push(route(virtual_input_id("desktop_playback", 0), physical_output_id(o, 0), 0.0));
            if out_ch >= 2 {
                cfg.routing.connections.push(route(virtual_input_id("desktop_playback", 1), physical_output_id(o, 1), 0.0));
            }
        }
        cfg.channel_names = names(&[
            ("vin:desktop_playback:0", "Desktop Left"),
            ("vin:desktop_playback:1", "Desktop Right"),
            ("vout:desktop_recording:0", "Record Left"),
            ("vout:desktop_recording:1", "Record Right"),
        ]);
        out.push(builtin_profile(
            "general-desktop",
            "General Desktop Audio",
            "Routes applications playing into the ASIO4LINUX Virtual Input to your default speakers, with a Virtual Output for recording the desktop mix. No physical inputs are opened, so there is no microphone feedback risk.",
            cfg,
        ));
    }

    // 2. DJ Studio ------------------------------------------------------------
    {
        let mut cfg = EngineConfig::default();
        cfg.backend = BackendKind::PipeWire;
        cfg.sample_rate = 48_000;
        cfg.buffer_frames = 128;
        cfg.virtual_devices = vec![vdev("dj_recording", "DJ Recording", VirtualKind::Output, 2)];
        if let Some(i) = &in_id {
            cfg.input_devices = vec![i.clone()];
            if let Some(o) = &out_id {
                cfg.output_devices = vec![o.clone()];
            }
            cfg.routing.connections.push(route(physical_input_id(i, 0), virtual_output_id("dj_recording", 0), 0.0));
            if in_ch >= 2 {
                cfg.routing.connections.push(route(physical_input_id(i, 1), virtual_output_id("dj_recording", 1), 0.0));
            }
        }
        cfg.channel_names = names(&[
            ("vout:dj_recording:0", "DJ Left"),
            ("vout:dj_recording:1", "DJ Right"),
        ]);
        out.push(builtin_profile(
            "dj-studio",
            "DJ Studio",
            "Low-latency 128-frame capture from the primary input into the DJ Recording virtual output. Deliberately does not monitor input to speakers to avoid acoustic feedback; route to physical outputs in the matrix if your mixer is wired that way.",
            cfg,
        ));
    }

    // 3. DJ Master & Headphones ------------------------------------------------
    {
        let mut cfg = EngineConfig::default();
        cfg.backend = BackendKind::PipeWire;
        cfg.sample_rate = 48_000;
        cfg.buffer_frames = 256;
        cfg.virtual_devices = vec![
            vdev("dj_master", "DJ Master", VirtualKind::Input, 2),
            vdev("dj_headphones", "DJ Headphones", VirtualKind::Input, 2),
        ];
        cfg.channel_names = names(&[
            ("vin:dj_master:0", "Master Left"),
            ("vin:dj_master:1", "Master Right"),
            ("vin:dj_headphones:0", "Headphones Left"),
            ("vin:dj_headphones:1", "Headphones Right"),
        ]);
        let primary = default_out;
        let secondary = primary.and_then(|p| secondary_output(devices, &p.id));

        if let Some(p) = primary {
            cfg.output_devices.push(p.id.clone());
            cfg.routing.connections.push(route(
                virtual_input_id("dj_master", 0),
                physical_output_id(&p.id, 0),
                0.0,
            ));
            cfg.channel_names.insert(physical_output_id(&p.id, 0), "Master Out Left".to_string());
            if p.output_channels >= 2 {
                cfg.routing.connections.push(route(
                    virtual_input_id("dj_master", 1),
                    physical_output_id(&p.id, 1),
                    0.0,
                ));
                cfg.channel_names.insert(physical_output_id(&p.id, 1), "Master Out Right".to_string());
            }
        }
        if let Some(s) = secondary {
            cfg.output_devices.push(s.id.clone());
            cfg.routing.connections.push(route(
                virtual_input_id("dj_headphones", 0),
                physical_output_id(&s.id, 0),
                0.0,
            ));
            cfg.channel_names.insert(physical_output_id(&s.id, 0), "Headphones Out Left".to_string());
            if s.output_channels >= 2 {
                cfg.routing.connections.push(route(
                    virtual_input_id("dj_headphones", 1),
                    physical_output_id(&s.id, 1),
                    0.0,
                ));
                cfg.channel_names.insert(physical_output_id(&s.id, 1), "Headphones Out Right".to_string());
            }
        }
        let description = match (primary, secondary) {
            (Some(p), Some(s)) => format!(
                "DJ dual-output setup. Applications play master audio into the DJ Master virtual input and cue/headphone audio into DJ Headphones. Master is routed to {} and headphones to {}. In your DJ application select “ASIO4LINUX Virtual Input: DJ Master” for the Master output and “ASIO4LINUX Virtual Input: DJ Headphones” for the Headphones output. Each route has its own gain in the Routing Matrix.",
                p.name, s.name
            ),
            (Some(p), None) => format!(
                "Only one usable playback device ({}) was found. DJ Master is routed to it, but a second stereo output is needed for separate headphones. Connect another output (for example the onboard headphone jack), refresh hardware, and route the DJ Headphones virtual input to it in the Routing Matrix.",
                p.name
            ),
            _ => "No PipeWire playback device is currently available. Connect speaker and headphone outputs, then route DJ Master and DJ Headphones in the Routing Matrix.".to_string(),
        };
        out.push(builtin_profile("dj-master-headphones", "DJ Master & Headphones", &description, cfg));
    }

    // 4. Recording Studio -----------------------------------------------------
    {
        let mut cfg = EngineConfig::default();
        cfg.backend = BackendKind::PipeWire;
        let supports_96k = default_in.map(|d| d.supports_rate(crate::device::ChannelDirection::Input, 96_000)).unwrap_or(false);
        cfg.sample_rate = if supports_96k { 96_000 } else { 48_000 };
        cfg.buffer_frames = 64;
        cfg.virtual_devices = vec![vdev("studio_recording", "Studio Recording", VirtualKind::Output, 2)];
        cfg.channel_names = names(&[
            ("vout:studio_recording:0", "Record Left"),
            ("vout:studio_recording:1", "Record Right"),
        ]);
        if let Some(i) = &in_id {
            cfg.input_devices = vec![i.clone()];
            cfg.routing.connections.push(route(physical_input_id(i, 0), virtual_output_id("studio_recording", 0), 0.0));
            if in_ch >= 2 {
                cfg.routing.connections.push(route(physical_input_id(i, 1), virtual_output_id("studio_recording", 1), 0.0));
            }
        }
        out.push(builtin_profile(
            "recording-studio",
            "Recording Studio",
            "64-frame capture from the primary input straight into the Studio Recording virtual output, at 96 kHz when the interface supports it. No physical output is opened, keeping the monitoring path under your DAW's control.",
            cfg,
        ));
    }

    // 4. Podcast Studio -------------------------------------------------------
    {
        let mut cfg = EngineConfig::default();
        cfg.backend = BackendKind::PipeWire;
        cfg.sample_rate = 48_000;
        cfg.buffer_frames = 256;
        cfg.virtual_devices = vec![
            vdev("remote_guest", "Remote Guest", VirtualKind::Input, 1),
            vdev("podcast_mix", "Podcast Mix", VirtualKind::Output, 2),
        ];
        if let Some(i) = &in_id {
            cfg.input_devices = vec![i.clone()];
            cfg.routing.connections.push(route(physical_input_id(i, 0), virtual_output_id("podcast_mix", 0), 0.0));
        }
        if let Some(o) = &out_id {
            cfg.output_devices = vec![o.clone()];
        }
        cfg.routing.connections.push(route(virtual_input_id("remote_guest", 0), virtual_output_id("podcast_mix", 1), 0.0));
        cfg.channel_names = names(&[
            ("vout:podcast_mix:0", "Host"),
            ("vout:podcast_mix:1", "Guest"),
            ("vin:remote_guest:0", "Remote Guest"),
        ]);
        out.push(builtin_profile(
            "podcast-studio",
            "Podcast Studio",
            "Mixes the first physical input (Microphone 1) and remote guest audio from the Remote Guest virtual input into a stereo Podcast Mix virtual output, with separate Host and Guest channels for your recorder.",
            cfg,
        ));
    }

    // 5. Radio Broadcast ------------------------------------------------------
    {
        let mut cfg = EngineConfig::default();
        cfg.backend = BackendKind::PipeWire;
        cfg.sample_rate = 48_000;
        cfg.buffer_frames = 128;
        cfg.virtual_devices = vec![vdev("broadcast_bus", "Broadcast Bus", VirtualKind::Output, 2)];
        if let Some(i) = &in_id {
            cfg.input_devices = vec![i.clone()];
            cfg.routing.connections.push(route(physical_input_id(i, 0), virtual_output_id("broadcast_bus", 0), 0.0));
            if in_ch >= 2 {
                cfg.routing.connections.push(route(physical_input_id(i, 1), virtual_output_id("broadcast_bus", 1), 0.0));
            }
        }
        if let Some(o) = &out_id {
            cfg.output_devices = vec![o.clone()];
        }
        cfg.channel_names = names(&[
            ("vout:broadcast_bus:0", "Programme Left"),
            ("vout:broadcast_bus:1", "Programme Right"),
        ]);
        out.push(builtin_profile(
            "radio-broadcast",
            "Radio Broadcast",
            "Low-latency 128-frame feed of the first two physical inputs into the stereo Broadcast Bus virtual output for your encoder or playout system.",
            cfg,
        ));
    }

    // 6. Live Performance -----------------------------------------------------
    {
        let mut cfg = EngineConfig::default();
        cfg.backend = BackendKind::PipeWire;
        cfg.sample_rate = 48_000;
        cfg.buffer_frames = 128;
        if let Some(i) = &in_id {
            cfg.input_devices = vec![i.clone()];
            if let Some(o) = &out_id {
                cfg.output_devices = vec![o.clone()];
                cfg.routing.connections.push(route(physical_input_id(i, 0), physical_output_id(o, 0), 0.0));
                if in_ch >= 2 && out_ch >= 2 {
                    cfg.routing.connections.push(route(physical_input_id(i, 1), physical_output_id(o, 1), 0.0));
                }
            }
        }
        cfg.channel_names = names(&[
            ("in:primary:0", "Live In Left"),
            ("in:primary:1", "Live In Right"),
            ("out:primary:0", "Live Out Left"),
            ("out:primary:1", "Live Out Right"),
        ]);
        out.push(builtin_profile(
            "live-performance",
            "Live Performance",
            "Direct 128-frame routing from the first two physical inputs to the first two physical outputs. Use only with line-level sources or a mixer that will not create an acoustic feedback loop between microphones and speakers.",
            cfg,
        ));
    }

    out
}

/// Persistent store for user profiles. Each profile lives in its own TOML file.
pub struct ProfileStore {
    dir: PathBuf,
}

impl ProfileStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn default_store() -> Self {
        Self::new(paths::profiles_dir())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn ensure_dir(&self) -> Result<(), String> {
        fs::create_dir_all(&self.dir).map_err(|e| format!("cannot create profiles directory {}: {e}", self.dir.display()))
    }

    fn file_for(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.toml"))
    }

    fn write_profile(&self, profile: &Profile) -> Result<(), String> {
        self.ensure_dir()?;
        let text = toml::to_string_pretty(profile).map_err(|e| format!("could not serialise profile: {e}"))?;
        let target = self.file_for(&profile.id);
        let tmp = target.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        fs::rename(&tmp, &target).map_err(|e| format!("could not replace {}: {e}", target.display()))?;
        Ok(())
    }

    fn read_custom_file(path: &Path) -> Result<Profile, String> {
        let text = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut profile: Profile = toml::from_str(&text).map_err(|e| format!("invalid profile file {}: {e}", path.display()))?;
        profile.builtin = false;
        Ok(profile)
    }

    /// All profiles: built-in templates first, then user profiles sorted by name.
    pub fn list(&self, devices: &DeviceList) -> Vec<Profile> {
        let mut profiles = builtin_profiles(devices);
        let mut custom = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                    continue;
                }
                match Self::read_custom_file(&path) {
                    Ok(p) => custom.push(p),
                    Err(e) => eprintln!("a4l-engine: ignoring unreadable profile: {e}"),
                }
            }
        }
        custom.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        profiles.extend(custom);
        profiles
    }

    /// Find a profile by id (built-in or user).
    pub fn get(&self, id: &str, devices: &DeviceList) -> Option<Profile> {
        if id.starts_with("builtin:") {
            return builtin_profiles(devices).into_iter().find(|p| p.id == id);
        }
        if id.contains('/') || id.contains("..") {
            return None;
        }
        Self::read_custom_file(&self.file_for(id)).ok()
    }

    fn unique_id(&self, name: &str, devices: &DeviceList) -> String {
        let base = crate::routing::sanitize_id(name);
        let base = if base.is_empty() { "profile".to_string() } else { base };
        let builtin_ids: Vec<String> = builtin_profiles(devices).into_iter().map(|p| p.id).collect();
        let mut candidate = base.clone();
        let mut n = 2;
        loop {
            let taken = self.file_for(&candidate).exists()
                || builtin_ids.iter().any(|b| b == &candidate || b == &format!("builtin:{candidate}"));
            if !taken {
                return candidate;
            }
            candidate = format!("{base}-{n}");
            n += 1;
        }
    }

    /// Create a new custom profile, or update an existing custom profile if
    /// `id` is supplied.
    pub fn save(
        &self,
        id: Option<&str>,
        name: &str,
        description: &str,
        config: EngineConfig,
        devices: &DeviceList,
    ) -> Result<Profile, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("profile name must not be empty".to_string());
        }
        let ts = now_rfc3339();
        if let Some(id) = id {
            if id.starts_with("builtin:") {
                return Err("built-in profiles cannot be overwritten; duplicate the profile instead".to_string());
            }
            if let Some(mut existing) = self.get(id, devices) {
                existing.name = name.to_string();
                existing.description = description.to_string();
                existing.updated_at = ts;
                existing.config = config;
                self.write_profile(&existing)?;
                return Ok(existing);
            }
        }
        let id = match id {
            Some(id) if !id.trim().is_empty() => {
                if id.contains('/') || id.contains("..") || id.starts_with("builtin:") {
                    return Err("invalid profile id".to_string());
                }
                if self.file_for(id).exists() {
                    self.unique_id(name, devices)
                } else {
                    id.to_string()
                }
            }
            _ => self.unique_id(name, devices),
        };
        let profile = Profile {
            id,
            name: name.to_string(),
            description: description.to_string(),
            builtin: false,
            created_at: ts.clone(),
            updated_at: ts,
            config,
        };
        self.write_profile(&profile)?;
        Ok(profile)
    }

    pub fn duplicate(&self, id: &str, devices: &DeviceList) -> Result<Profile, String> {
        let source = self.get(id, devices).ok_or_else(|| format!("profile '{id}' was not found"))?;
        let name = format!("{} Copy", source.name);
        let new_id = self.unique_id(&name, devices);
        self.save(Some(&new_id), &name, &source.description, source.config, devices)
    }

    pub fn rename(&self, id: &str, new_name: &str, devices: &DeviceList) -> Result<Profile, String> {
        if id.starts_with("builtin:") {
            return Err("built-in profiles cannot be renamed; duplicate the profile instead".to_string());
        }
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err("profile name must not be empty".to_string());
        }
        let mut p = self.get(id, devices).ok_or_else(|| format!("profile '{id}' was not found"))?;
        p.name = new_name.to_string();
        p.updated_at = now_rfc3339();
        self.write_profile(&p)?;
        Ok(p)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        if id.starts_with("builtin:") {
            return Err("built-in profiles cannot be deleted".to_string());
        }
        if id.contains('/') || id.contains("..") {
            return Err("invalid profile id".to_string());
        }
        let path = self.file_for(id);
        if !path.exists() {
            return Err(format!("profile '{id}' was not found"));
        }
        fs::remove_file(&path).map_err(|e| format!("could not delete profile: {e}"))
    }

    /// Export a profile as a portable TOML document. Writes to `path` when
    /// given, otherwise to the default exports directory. Returns
    /// `(written_path, content, suggested_filename)`.
    pub fn export(&self, id: &str, path: Option<&str>, devices: &DeviceList) -> Result<(String, String, String), String> {
        let profile = self.get(id, devices).ok_or_else(|| format!("profile '{id}' was not found"))?;
        let file = ProfileFile::new(profile.clone());
        let content = toml::to_string_pretty(&file).map_err(|e| format!("could not serialise profile: {e}"))?;
        let filename = format!("{}.a4l-profile.toml", profile.id.replace([':', '/'], "-"));
        let target = match path {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p),
            _ => paths::exports_dir().join(&filename),
        };
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        }
        fs::write(&target, &content).map_err(|e| format!("could not write {}: {e}", target.display()))?;
        Ok((target.to_string_lossy().to_string(), content, filename))
    }

    /// Import a profile from TOML content or a file path. The imported profile
    /// is always stored as a new user profile (never overwriting existing ones).
    pub fn import(&self, content: Option<&str>, path: Option<&str>, devices: &DeviceList) -> Result<Profile, String> {
        let text = match (content, path) {
            (Some(c), _) if !c.trim().is_empty() => c.to_string(),
            (_, Some(p)) if !p.trim().is_empty() => {
                fs::read_to_string(p).map_err(|e| format!("cannot read {}: {e}", p))?
            }
            _ => return Err("provide profile content or a file path".to_string()),
        };
        // Accept a ProfileFile wrapper, a bare Profile, or a raw EngineConfig
        // (the latter is wrapped as a profile so users can import config.toml).
        let candidate = if let Ok(pf) = toml::from_str::<ProfileFile>(&text) {
            if pf.format != PROFILE_FORMAT {
                return Err(format!("unsupported profile format '{}'", pf.format));
            }
            if pf.format_version > PROFILE_FORMAT_VERSION {
                return Err(format!(
                    "profile format version {} is newer than supported version {}",
                    pf.format_version, PROFILE_FORMAT_VERSION
                ));
            }
            pf.profile
        } else if let Ok(p) = toml::from_str::<Profile>(&text) {
            p
        } else if let Ok(cfg) = toml::from_str::<EngineConfig>(&text) {
            Profile {
                id: String::new(),
                name: "Imported Configuration".to_string(),
                description: String::new(),
                builtin: false,
                created_at: String::new(),
                updated_at: String::new(),
                config: cfg,
            }
        } else {
            return Err("file is not a valid ASIO4LINUX profile or configuration".to_string());
        };
        let name = if candidate.name.trim().is_empty() { "Imported Profile".to_string() } else { candidate.name.clone() };
        let id = self.unique_id(&name, devices);
        self.save(Some(&id), &name, &candidate.description, candidate.config, devices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("a4l-profiles-test-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn builtins_are_generated_for_available_devices() {
        let devices = DeviceList::default();
        let p = builtin_profiles(&devices);
        assert_eq!(p.len(), 7);
        assert!(p.iter().all(|x| x.builtin && x.id.starts_with("builtin:")));
        assert!(p.iter().any(|x| x.name == "DJ Studio"));
        assert!(p.iter().any(|x| x.id == "builtin:dj-master-headphones"));
    }

    #[test]
    fn crud_export_import_roundtrip() {
        let dir = temp_dir("crud");
        let store = ProfileStore::new(&dir);
        let devices = DeviceList::default();
        let mut cfg = EngineConfig::default();
        cfg.buffer_frames = 128;
        let saved = store.save(None, "My Studio", "test", cfg.clone(), &devices).unwrap();
        assert_eq!(saved.id, "my_studio");
        let listed = store.list(&devices);
        assert!(listed.iter().any(|p| p.id == "my_studio"));
        let dup = store.duplicate("my_studio", &devices).unwrap();
        assert!(dup.name.contains("Copy"));
        let renamed = store.rename("my_studio", "Renamed", &devices).unwrap();
        assert_eq!(renamed.name, "Renamed");
        let target = dir.join("export.toml");
        let (path, content, _name) = store.export("my_studio", Some(target.to_str().unwrap()), &devices).unwrap();
        assert!(content.contains("format = \"asio4linux-profile\""));
        assert!(Path::new(&path).exists());
        let imported = store.import(Some(&content), None, &devices).unwrap();
        assert_ne!(imported.id, "my_studio");
        assert_eq!(imported.config.buffer_frames, 128);
        assert!(store.rename("builtin:general-desktop", "x", &devices).is_err());
        assert!(store.delete("builtin:general-desktop").is_err());
        store.delete("my_studio").unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
