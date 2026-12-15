use crate::model::{Dashboard, Sort};
use std::{env, fs, io, path::PathBuf};

pub const MIN_MS: u64 = 100;
pub const MAX_MS: u64 = 86_400_000;
pub const PRESETS: [[bool; 4]; 4] = [
    [true; 4],
    [true, false, false, true],
    [true, true, true, false],
    [true, false, true, false],
];
const PANELS: [&str; 4] = ["cpu", "mem", "net", "proc"];
const HELP: &str = "\
pybtop-rs — native Linux and macOS resource monitor
Usage: pybtop-rs [options]
  -u, --update MS     Sampling interval (100–86400000 ms)
  -p, --preset ID     0 all, 1 CPU/processes, 2 system, 3 CPU/network
  -lc, --low-color    Use basic terminal colors (-t on, +t off)
  --no-gpu            Start without loading NVIDIA libraries (5 enables GPU monitoring)
  --debug             Print startup and drawing times on exit
  --utf-force         Assume a UTF-8 terminal (already the default)
  -v, --version       Print version
  -h, --help          Show this help

Press ? for shortcuts, / for live process filtering, q to quit.";

#[derive(Default)]
pub struct Cli {
    pub interval: Option<u64>,
    pub preset: Option<usize>,
    pub low_color: Option<bool>,
    pub no_gpu: bool,
    pub debug: bool,
}

pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<Cli>, String> {
    let mut cli = Cli::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(None);
            }
            "-v" | "--version" => {
                println!("pybtop-rs {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "-p" | "--preset" => {
                let id = args
                    .next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&n| n <= 9)
                    .ok_or("Expected preset ID 0–9")?;
                cli.preset = Some(id.min(PRESETS.len() - 1));
            }
            "-u" | "--update" => {
                let ms = args
                    .next()
                    .and_then(|v| v.parse::<i64>().ok())
                    .ok_or("Expected an update interval in milliseconds")?;
                cli.interval = Some(ms.clamp(MIN_MS as i64, MAX_MS as i64) as u64);
            }
            "-t" | "--tty_on" | "-lc" | "--low-color" => cli.low_color = Some(true),
            "+t" | "--tty_off" => cli.low_color = Some(false),
            "--no-gpu" => cli.no_gpu = true,
            "--debug" => cli.debug = true,
            "--utf-force" => (),
            _ => return Err(format!("Unknown option {arg:?}. Try --help.")),
        }
    }
    Ok(Some(cli))
}

pub fn directory() -> Option<PathBuf> {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|s| PathBuf::from(s).join(".config")))
        .map(|p| p.join("pybtop"))
}

pub struct Settings {
    pub d: Dashboard,
    pub hide_kernel: bool,
    pub iface: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            d: Dashboard {
                panels: PRESETS[0],
                interval: 2000,
                mem_bytes: true,
                show_gpu: true,
                show_disks: true,
                net_auto: true,
                net_sync: true,
                ..Dashboard::default()
            },
            hide_kernel: false,
            iface: String::new(),
        }
    }
}

impl Settings {
    pub fn load(cli: &Cli) -> Self {
        let mut settings = Self::default();
        if let Some(dir) = directory() {
            if let Ok(text) = fs::read_to_string(dir.join("rust.conf"))
                .or_else(|_| fs::read_to_string(dir.join("btop.conf")))
            {
                settings.apply(&text);
            }
        }
        let d = &mut settings.d;
        d.interval = cli.interval.unwrap_or(d.interval);
        d.low_color = cli.low_color.unwrap_or(d.low_color);
        if let Some(id) = cli.preset {
            settings.apply_preset(id);
        }
        settings
    }

    pub fn apply_preset(&mut self, id: usize) {
        self.d.preset = Some(id);
        self.d.panels = PRESETS[id];
        self.d.cpu_bottom = id == 1;
        self.d.proc_left = false;
        self.d.mem_below_net = false;
    }

    fn apply(&mut self, text: &str) {
        let d = &mut self.d;
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let v = value.trim().trim_matches('"');
            let flag = |old| match v {
                "True" | "true" => true,
                "False" | "false" => false,
                _ => old,
            };
            match key.trim() {
                "shown_boxes" => {
                    d.panels = PANELS.map(|name| v.split_whitespace().any(|s| s == name))
                }
                "update_ms" => d.interval = v.parse().unwrap_or(d.interval).clamp(MIN_MS, MAX_MS),
                "proc_tree" => d.tree = flag(d.tree),
                "cpu_bottom" => d.cpu_bottom = flag(d.cpu_bottom),
                "proc_left" => d.proc_left = flag(d.proc_left),
                "mem_below_net" => d.mem_below_net = flag(d.mem_below_net),
                "proc_sorting" => {
                    d.sort = Sort::ALL
                        .into_iter()
                        .find(|s| s.label() == v)
                        .unwrap_or_default()
                }
                "proc_reversed" => d.reverse = flag(d.reverse),
                "proc_per_core" => d.per_core = flag(d.per_core),
                "proc_mem_bytes" => d.mem_bytes = flag(d.mem_bytes),
                "proc_filter_kernel" => self.hide_kernel = flag(self.hide_kernel),
                "show_disks" => d.show_disks = flag(d.show_disks),
                "show_gpu_info" => d.show_gpu = v != "Off",
                "io_mode" => d.io_mode = flag(d.io_mode),
                "net_auto" => d.net_auto = flag(d.net_auto),
                "net_sync" => d.net_sync = flag(d.net_sync),
                "net_iface" => self.iface = v.to_owned(),
                "force_tty" => d.low_color = flag(d.low_color),
                _ => (),
            }
        }
    }

    pub fn serialize(&self) -> String {
        let d = &self.d;
        let panels = PANELS
            .into_iter()
            .zip(d.panels)
            .filter_map(|(s, on)| on.then_some(s))
            .collect::<Vec<_>>()
            .join(" ");
        let gpu = if d.show_gpu { "Auto" } else { "Off" };
        let mut text = format!(
            "shown_boxes = \"{panels}\"\nupdate_ms = {}\nproc_sorting = \"{}\"\nshow_gpu_info = \"{gpu}\"\nnet_iface = \"{}\"\n",
            d.interval, d.sort.label(), self.iface
        );
        for (key, enabled) in [
            ("cpu_bottom", d.cpu_bottom),
            ("proc_left", d.proc_left),
            ("mem_below_net", d.mem_below_net),
            ("proc_tree", d.tree),
            ("proc_reversed", d.reverse),
            ("proc_per_core", d.per_core),
            ("proc_mem_bytes", d.mem_bytes),
            ("proc_filter_kernel", self.hide_kernel),
            ("show_disks", d.show_disks),
            ("io_mode", d.io_mode),
            ("net_auto", d.net_auto),
            ("net_sync", d.net_sync),
            ("force_tty", d.low_color),
        ] {
            text.push_str(key);
            text.push_str(if enabled { " = True\n" } else { " = False\n" });
        }
        text
    }
}

pub fn save(text: &str) -> io::Result<()> {
    if let Some(dir) = directory() {
        fs::create_dir_all(&dir)?;
        let tmp = dir.join(format!("rust.conf.{}.tmp", std::process::id()));
        fs::write(&tmp, text)?;
        fs::rename(tmp, dir.join("rust.conf"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_python_settings_and_round_trip() {
        let mut s = Settings::default();
        s.apply("proc_sorting = \"cpu direct\"\nupdate_ms = 2\nshown_boxes = \"net proc\"\nproc_tree = True\nshow_gpu_info = \"Off\"");
        assert_eq!(s.d.sort, Sort::Cpu);
        assert_eq!(s.d.interval, MIN_MS);
        assert_eq!(s.d.panels, [false, false, true, true]);
        let mut other = Settings::default();
        other.apply(&s.serialize());
        assert!(other.d.tree && !other.d.show_gpu);
        assert_eq!(s.serialize(), other.serialize());
    }

    #[test]
    fn cli_rejects_bad_presets_and_clamps_interval() {
        let args = |s: &str| parse(s.split_whitespace().map(String::from));
        assert!(args("-p 10").is_err());
        assert!(args("-u").is_err());
        assert_eq!(args("-u -1").unwrap().unwrap().interval, Some(MIN_MS));
    }
}
