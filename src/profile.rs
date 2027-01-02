//! Sound profiles: an output device and a saved foobar2000 DSP preset under one name ("Headphones",
//! "Speakers"). Listed first in the output device list of the bottom bar and in the command palette.

use crate::app::App;
use crate::fb;
use crate::lang::tr;
use crate::win::*;
use crate::Guid;

#[derive(Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub out: Guid,
    pub dev: Guid,
    /// Name of the DSP preset; empty: the DSPs stay as they are.
    pub preset: String,
}

/// What a row of the output device list does.
#[derive(Clone, Copy)]
pub enum Act {
    None,
    Device(Guid, Guid),
    Preset(usize),
    Profile(usize),
    Save,
    Remove(usize),
}

fn hex(g: &Guid) -> String {
    let d = g.d4.iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!("{:08x}{:04x}{:04x}{d}", g.d1, g.d2, g.d3)
}
fn unhex(s: &str) -> Option<Guid> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let n = |a: usize, b: usize| u32::from_str_radix(&s[a..b], 16).ok();
    let mut d4 = [0u8; 8];
    for (i, b) in d4.iter_mut().enumerate() {
        *b = n(16 + i * 2, 18 + i * 2)? as u8;
    }
    Some(Guid::new(n(0, 8)?, n(8, 12)? as u16, n(12, 16)? as u16, d4))
}
/// `profiles=` in nova.cfg: name, output, device and preset of each, all separated by tabs.
pub fn to_cfg(v: &[Profile]) -> String {
    let c = crate::cols::clean;
    v.iter().map(|p| format!("{}\t{}\t{}\t{}", c(&p.name), hex(&p.out), hex(&p.dev), c(&p.preset))).collect::<Vec<_>>().join("\t")
}
pub fn from_cfg(v: &str) -> Vec<Profile> {
    let f: Vec<&str> = v.split('\t').collect();
    f.chunks(4)
        .filter_map(|c| {
            let [name, out, dev, preset] = c else { return None };
            Some(Profile { name: name.to_string(), out: unhex(out)?, dev: unhex(dev)?, preset: preset.to_string() })
        })
        .collect()
}

impl App {
    /// Rows of the output device list and what each does; a label "" is a separator.
    pub fn device_rows(&self) -> (Vec<(String, bool)>, Vec<Act>) {
        let (list, cur) = fb::output_devices();
        let (presets, pcur) = fb::dsp_presets();
        let now = cur.and_then(|i| list.get(i)).map(|d| (d.1, d.2));
        let pname = pcur.and_then(|i| presets.get(i)).cloned().unwrap_or_default();
        let active = self.profiles.iter().position(|p| Some((p.out, p.dev)) == now && (p.preset.is_empty() || p.preset == pname));
        let mut v: Vec<(String, bool, Act)> = self.profiles.iter().enumerate().map(|(i, p)| (p.name.clone(), Some(i) == active, Act::Profile(i))).collect();
        let sep = || (String::new(), false, Act::None);
        if !v.is_empty() {
            v.push(sep());
        }
        v.extend(list.into_iter().enumerate().map(|(i, (n, o, d))| (n, Some(i) == cur, Act::Device(o, d))));
        if !presets.is_empty() {
            v.push(sep());
            v.extend(presets.into_iter().enumerate().map(|(i, n)| (format!("DSP: {n}"), Some(i) == pcur, Act::Preset(i))));
        }
        if now.is_some() {
            v.push(sep());
            v.push((tr("Save device and DSP as a profile…").to_string(), false, Act::Save));
        }
        if let Some(i) = active {
            v.push((tr("Remove the profile \"{name}\"").replace("{name}", &self.profiles[i].name), false, Act::Remove(i)));
        }
        v.into_iter().map(|(s, on, a)| ((s, on), a)).unzip()
    }
    pub fn device_pick(&mut self, a: Act) {
        match a {
            Act::None => {}
            Act::Device(o, d) => fb::set_output_device(&o, &d),
            Act::Preset(i) => fb::select_dsp_preset(i),
            Act::Profile(i) => self.profile_apply(i),
            Act::Save => self.run_later(crate::palette::Cmd::ProfileSave),
            Act::Remove(i) if i < self.profiles.len() => {
                self.profiles.remove(i);
                self.save_config();
            }
            Act::Remove(_) => {}
        }
    }
    pub fn profile_apply(&mut self, i: usize) {
        let Some(p) = self.profiles.get(i).cloned() else { return };
        if !fb::output_devices().0.iter().any(|d| (d.1, d.2) == (p.out, p.dev)) {
            self.status = tr("This profile's device is not connected.").to_string();
            self.invalidate_all();
            return;
        }
        // the DSPs first: the device change restarts the output once, with the right chain
        if let Some(k) = fb::dsp_presets().0.iter().position(|n| !p.preset.is_empty() && *n == p.preset) {
            fb::select_dsp_preset(k);
        }
        fb::set_output_device(&p.out, &p.dev);
    }
}

/// Asks for a name and saves the device and DSP preset in use. Runs a dialog: call with the app NOT borrowed.
pub unsafe fn save(owner: HWND) {
    let (list, cur) = fb::output_devices();
    let Some((name, out, dev)) = cur.and_then(|i| list.into_iter().nth(i)) else { return };
    let (presets, pcur) = fb::dsp_presets();
    let preset = pcur.and_then(|i| presets.into_iter().nth(i)).unwrap_or_default();
    let hint = if preset.is_empty() {
        tr("No saved DSP preset is active: the profile will switch the device only. Save your DSP chain under a name in Preferences > DSP Manager to include it.").to_string()
    } else {
        format!("{name}  +  DSP: {preset}")
    };
    let font = crate::ui::with_app(|a| a.edit_font_handle()).unwrap_or(std::ptr::null_mut());
    let Some(v) = crate::smart::prompt(owner, font, tr("New sound profile"), &[(tr("Name"), "")], &hint, tr("Save")) else { return };
    let n = crate::cols::clean(&v[0]);
    let p = Profile { name: if n.is_empty() { name } else { n }, out, dev, preset };
    crate::ui::with_app(|a| {
        a.profiles.retain(|x| x.name != p.name); // the same name replaces
        a.profiles.push(p);
        a.save_config();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cfg_roundtrip() {
        let g = Guid::new(0x1add4dc4, 0xb278, 0x4a0c, [0xa1, 5, 0x26, 0x29, 0xf4, 0xb3, 0x12, 0xf4]);
        let z = Guid::new(0, 0, 0, [0; 8]);
        let v = vec![Profile { name: "Kulaklık".into(), out: g, dev: z, preset: "Flat".into() }, Profile { name: "B".into(), out: z, dev: g, preset: String::new() }];
        assert!(from_cfg(&to_cfg(&v)) == v);
        assert!(from_cfg("").is_empty() && from_cfg("a\tzz\tb\tc").is_empty());
    }
}
