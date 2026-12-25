use std::{
    collections::HashMap,
    env, fs,
    fs::Metadata,
    io::{self, IsTerminal},
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy)]
enum Sort { Name, Time, Size }

struct Opt {
    all: bool,
    long: bool,
    recursive: bool,
    reverse: bool,
    human: bool,
    directory: bool,
    inode: bool,
    classify: bool,
    sort: Sort,
    color: bool,
}

struct IdMaps {
    users: HashMap<u32, String>,
    groups: HashMap<u32, String>,
}

impl IdMaps {
    fn load() -> Self {
        Self {
            users: load_ids("/etc/passwd"),
            groups: load_ids("/etc/group"),
        }
    }

    fn user(&self, uid: u32) -> String {
        self.users.get(&uid).cloned().unwrap_or_else(|| uid.to_string())
    }

    fn group(&self, gid: u32) -> String {
        self.groups.get(&gid).cloned().unwrap_or_else(|| gid.to_string())
    }
}

fn load_ids(file: &str) -> HashMap<u32, String> {
    let mut map = HashMap::new();
    let Ok(text) = fs::read_to_string(file) else { return map; };

    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut cols = line.split(':');
        if let (Some(name), Some(_), Some(id_str)) = (cols.next(), cols.next(), cols.next()) {
            if !name.is_empty() {
                if let Ok(id) = id_str.parse::<u32>() {
                    map.entry(id).or_insert_with(|| name.to_string());
                }
            }
        }
    }
    map
}

struct Item {
    name: String,
    path: PathBuf,
    meta: Metadata,
}

// 파일 권한 문자열
fn mode(m: &Metadata) -> String {
    let p = m.permissions().mode();
    let f = m.file_type();

    let mut s = String::from(
        if f.is_dir() { "d" }
        else if f.is_symlink() { "l" }
        else if f.is_fifo() { "p" }
        else if f.is_socket() { "s" }
        else { "-" }
    );

    for (bit, ch) in [
        (0o400, 'r'), (0o200, 'w'), (0o100, 'x'),
        (0o040, 'r'), (0o020, 'w'), (0o010, 'x'),
        (0o004, 'r'), (0o002, 'w'), (0o001, 'x'),
    ] {
        s.push(if p & bit != 0 { ch } else { '-' });
    }

    for (bit, pos, lower, upper) in [
        (0o4000, 3, 's', 'S'),
        (0o2000, 6, 's', 'S'),
        (0o1000, 9, 't', 'T'),
    ] {
        if p & bit != 0 {
            s.replace_range(pos..pos + 1, &if s.as_bytes()[pos] == b'x' {
                lower.to_string()
            } else {
                upper.to_string()
            });
        }
    }
    s
}

// 파일 크기 표시
fn size(n: u64, human: bool) -> String {
    if !human { return n.to_string(); }

    let mut v = n as f64;
    let units = ["B", "K", "M", "G", "T", "P"];
    let mut i = 0;

    while v >= 1024.0 && i < 5 {
        v /= 1024.0;
        i += 1;
    }

    if i == 0 { format!("{}B", n) }
    else { format!("{:.1}{}", v, units[i]) }
}

// 파일 종류 접미사
fn suffix(m: &Metadata, enabled: bool) -> &'static str {
    if !enabled { return ""; }

    let f = m.file_type();

    if f.is_dir() { "/" }
    else if f.is_symlink() { "@" }
    else if f.is_fifo() { "|" }
    else if f.is_socket() { "=" }
    else if m.permissions().mode() & 0o111 != 0 { "*" }
    else { "" }
}

// 파일 이름 색상
fn colored(name: &str, path: &Path, m: &Metadata, enabled: bool) -> String {
    if !enabled { return name.into(); }

    let f = m.file_type();
    let c = if f.is_symlink() {
        if fs::metadata(path).is_ok() { 36 } else { 31 }
    } else if f.is_dir() { 34 }
    else if f.is_fifo() || f.is_socket() { 35 }
    else if m.permissions().mode() & 0o111 != 0 { 32 }
    else { return name.into(); };

    format!("\x1b[{}m{}\x1b[0m", c, name)
}

// UTC 시간 표시
fn date(t: i64) -> String {
    let days = t.div_euclid(86400);
    let sec = t.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    y += (m <= 2) as i64;

    format!("{:04}-{:02}-{:02} {:02}:{:02}",
        y, m, d, sec / 3600, sec % 3600 / 60)
}

// 항목 출력
fn print(item: &Item, o: &Opt, ids: &IdMaps) {
    let m = &item.meta;
    let mut label = format!("{}{}",
        colored(&item.name, &item.path, m, o.color),
        suffix(m, o.classify));

    if o.long && m.file_type().is_symlink() {
        if let Ok(target) = fs::read_link(&item.path) {
            label = format!("{} -> {}", label, target.display());
        }
    }

    if o.inode { print!("{:>10} ", m.ino()); }

    if o.long {
        println!("{} {:>3} {:<8} {:<8} {:>8} {} {}",
            mode(m), m.nlink(),
            ids.user(m.uid()),
            ids.group(m.gid()),
            size(m.size(), o.human),
            date(m.mtime()), label);
    } else {
        println!("{}", label);
    }
}

// 정렬
fn sort(items: &mut [Item], o: &Opt) {
    items.sort_by(|a, b| {
        let r = match o.sort {
            Sort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Sort::Time => b.meta.mtime().cmp(&a.meta.mtime())
                .then(b.meta.mtime_nsec().cmp(&a.meta.mtime_nsec())),
            Sort::Size => b.meta.size().cmp(&a.meta.size()),
        };
        if o.reverse { r.reverse() } else { r }
    });
}

// 디렉터리 목록
fn list(path: &Path, o: &Opt, ids: &IdMaps, header: bool, depth: usize) -> i32 {
    if depth > 100 {
        eprintln!("rls: 재귀 깊이 초과: {}", path.display());
        return 1;
    }

    let entries = match fs::read_dir(path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("rls: {}: {}", path.display(), e);
            return 1;
        }
    };

    let mut items = Vec::new();
    let mut status = 0;

    for entry in entries {
        let entry = match entry {
            Ok(v) => v,
            Err(e) => {
                eprintln!("rls: {}", e);
                status = 1;
                continue;
            }
        };

        let name = entry.file_name().to_string_lossy().into_owned();
        if !o.all && name.starts_with('.') { continue; }

        let entry_path = entry.path();
        match fs::symlink_metadata(&entry_path) {
            Ok(meta) => items.push(Item { name, path: entry_path, meta }),
            Err(e) => {
                eprintln!("rls: {}: {}", entry_path.display(), e);
                status = 1;
            }
        }
    }

    if o.all {
        for name in [".", ".."] {
            let p = path.join(name);
            if let Ok(meta) = fs::symlink_metadata(&p) {
                items.push(Item { name: name.into(), path: p, meta });
            }
        }
    }

    sort(&mut items, o);

    if header { println!("{}:", path.display()); }

    for item in &items { print(item, o, ids); }

    if o.recursive {
        for item in &items {
            if item.name != "." && item.name != ".."
                && item.meta.file_type().is_dir()
            {
                println!();
                status |= list(&item.path, o, ids, true, depth + 1);
            }
        }
    }

    status
}

// 옵션 처리 및 실행
fn main() {
    let mut o = Opt {
        all: false, long: false, recursive: false,
        reverse: false, human: false, directory: false,
        inode: false, classify: false, sort: Sort::Name,
        color: io::stdout().is_terminal(),
    };

    let mut paths = Vec::new();
    let mut end = false;

    for arg in env::args().skip(1) {
        if !end && arg == "--" { end = true; continue; }

        if !end && arg == "--help" {
            println!("사용법: rls [-alRrthd iFS] [--color=always|never|auto] [경로...]");
            return;
        }

        if !end && arg.starts_with("--color=") {
            o.color = match &arg[8..] {
                "always" => true,
                "never" => false,
                "auto" => io::stdout().is_terminal(),
                _ => {
                    eprintln!("잘못된 색상 옵션");
                    std::process::exit(2);
                }
            };
            continue;
        }

        if !end && arg.starts_with('-') && arg != "-" {
            for c in arg[1..].chars() {
                match c {
                    'a' => o.all = true,
                    'l' => o.long = true,
                    'R' => o.recursive = true,
                    'r' => o.reverse = true,
                    't' => o.sort = Sort::Time,
                    'S' => o.sort = Sort::Size,
                    'h' => o.human = true,
                    'd' => o.directory = true,
                    'i' => o.inode = true,
                    'F' => o.classify = true,
                    _ => {
                        eprintln!("알 수 없는 옵션: -{}", c);
                        std::process::exit(2);
                    }
                }
            }
        } else {
            paths.push(PathBuf::from(arg));
        }
    }

    if paths.is_empty() { paths.push(PathBuf::from(".")); }

    let ids = if o.long { IdMaps::load() } else { IdMaps { users: HashMap::new(), groups: HashMap::new() } };
    let multiple = paths.len() > 1;
    let mut status = 0;
    let mut printed = false;

    for path in &paths {
        let resolved = fs::metadata(path).or_else(|_| fs::symlink_metadata(path));
        match resolved {
            Ok(m) if m.is_dir() && !o.directory => {
                if printed { println!(); }
                status |= list(path, &o, &ids, multiple || o.recursive, 0);
                printed = true;
            }
            Ok(_) => {
                let meta = fs::symlink_metadata(path).unwrap_or_else(|_| fs::metadata(path).unwrap());
                let name = path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy().into_owned();
                print(&Item { name, path: path.clone(), meta }, &o, &ids);
                printed = true;
            }
            Err(e) => {
                eprintln!("rls: {}: {}", path.display(), e);
                status = 1;
            }
        }
    }

    if status != 0 { std::process::exit(1); }
}