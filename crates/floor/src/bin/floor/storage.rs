//! `floor kv` and `floor blob`: each project's durable KV namespace and blob prefix.

use std::io::{Read, Write};
use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Subcommand;
use floor::api::{
    BlobObject, BlobPage, BlobRule, BlobStore, CreateMultipart, DownloadUrlRequest, KvKey,
    KvNamespace, KvPage, Multipart, MultipartRef, SignParts, SignedParts, SignedUrl,
    UploadUrlRequest, UploadedPart,
};
use reqwest::Method;
use serde_json::json;

use crate::client::{Client, cli_error};
use crate::{print_json, print_table};

/// Files above this go up in parts (resumable); below, in one signed PUT.
const MULTIPART_OVER: u64 = 64 * 1024 * 1024;
const PART_SIZE: usize = 16 * 1024 * 1024;

#[derive(Subcommand)]
pub enum KvCmd {
    /// Every project's namespace, with counts.
    Namespaces,
    /// Keys in a namespace.
    List {
        project: String,
        #[arg(long)]
        prefix: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: i64,
    },
    /// Print a value (raw bytes to stdout).
    Get {
        project: String,
        key: String,
    },
    /// Store a value from --value, --file or stdin.
    Put {
        project: String,
        key: String,
        #[arg(long, conflicts_with = "file")]
        value: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
        #[arg(long, default_value = "text/plain; charset=utf-8")]
        content_type: String,
        /// Seconds until it expires.
        #[arg(long)]
        ttl: Option<i64>,
    },
    Delete {
        project: String,
        key: String,
    },
}

#[derive(Subcommand)]
pub enum BlobCmd {
    /// The store, with usage per project and lifecycle rules.
    Info {
        /// Count usage now instead of showing the last 15-minute count.
        #[arg(long)]
        scan: bool,
    },
    /// Objects under the project's prefix.
    Ls {
        project: String,
        #[arg(long)]
        prefix: Option<String>,
        #[arg(long, default_value_t = 100)]
        limit: usize,
    },
    /// Upload a file (multipart above 64 MiB).
    Put {
        project: String,
        file: PathBuf,
        /// Defaults to the file name.
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        content_type: Option<String>,
    },
    /// Download an object to a file (or stdout with `-o -`).
    Get {
        project: String,
        key: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Replace a file of the same name here (without `-o`, one is never overwritten).
        #[arg(long)]
        force: bool,
    },
    /// Print a signed download URL.
    Url {
        project: String,
        key: String,
        /// Seconds, up to 604800 (7 days).
        #[arg(long, default_value_t = 3600)]
        expires_in: u64,
    },
    Rm {
        project: String,
        key: String,
    },
    /// Show or replace lifecycle rules, e.g. `--rule photos/=90 --rule snapshots/=30`.
    Rules {
        project: String,
        /// `<prefix>=<days>`; replaces all rules. `--clear` removes them.
        #[arg(long = "rule")]
        rules: Vec<String>,
        #[arg(long, conflicts_with = "rules")]
        clear: bool,
    },
}

fn size(b: u64) -> String {
    let b = b as f64;
    match b {
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b if b >= 1e6 => format!("{:.1} MB", b / 1e6),
        b if b >= 1e3 => format!("{:.1} kB", b / 1e3),
        b => format!("{b} B"),
    }
}

/// Keys go into URL paths; keep `/` as is and escape the rest.
fn path_key(key: &str) -> String {
    key.split('/')
        .map(|seg| {
            seg.bytes()
                .map(|b| match b {
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                        (b as char).to_string()
                    }
                    _ => format!("%{b:02X}"),
                })
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn query(pairs: &[(&str, Option<String>)]) -> String {
    let q: Vec<String> = pairs
        .iter()
        .filter_map(|(k, v)| {
            v.as_ref()
                .map(|v| format!("{k}={}", path_key(v).replace('/', "%2F")))
        })
        .collect();
    if q.is_empty() {
        String::new()
    } else {
        format!("?{}", q.join("&"))
    }
}

pub async fn kv(client: &Client, cmd: KvCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        KvCmd::Namespaces => {
            let list: Vec<KvNamespace> = client.rows(None, "/v1/kv", "kv-usage").await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 5]> = list
                .iter()
                .map(|n| {
                    [
                        n.project.clone(),
                        n.keys.to_string(),
                        size(n.bytes as u64),
                        n.cached_keys.map_or("—".into(), |c| c.to_string()),
                        n.reads_per_minute.to_string(),
                    ]
                })
                .collect();
            print_table(
                [
                    "NAMESPACE",
                    "DURABLE KEYS",
                    "SIZE",
                    "CACHED KEYS",
                    "READS/MIN",
                ],
                &rows,
            );
        }
        KvCmd::List {
            project,
            prefix,
            limit,
        } => {
            let page: KvPage = client
                .floor()
                .project(&project)
                .kv()
                .list(prefix.as_deref(), None, Some(limit.clamp(1, 10_000) as u32))
                .await
                .map_err(cli_error)?;
            if json {
                return print_json(&page);
            }
            let rows: Vec<[String; 4]> = page
                .keys
                .iter()
                .map(|k| {
                    [
                        k.key.clone(),
                        size(k.size as u64),
                        k.content_type.clone(),
                        k.expires_at.map_or("never".into(), |t| {
                            t.format(&time::format_description::well_known::Rfc3339)
                                .unwrap_or_default()
                        }),
                    ]
                })
                .collect();
            print_table(["KEY", "SIZE", "TYPE", "EXPIRES"], &rows);
            if page.next.is_some() {
                println!("… more; narrow with --prefix or raise --limit");
            }
        }
        KvCmd::Get { project, key } => {
            let Some(v) = client
                .floor()
                .project(&project)
                .kv()
                .get(&key)
                .await
                .map_err(cli_error)?
            else {
                bail!("{project} has no key {key}");
            };
            std::io::stdout().write_all(&v.bytes)?;
        }
        KvCmd::Put {
            project,
            key,
            value,
            file,
            content_type,
            ttl,
        } => {
            let body = match (value, file) {
                (Some(v), _) => v.into_bytes(),
                (None, Some(f)) => {
                    std::fs::read(&f).with_context(|| format!("reading {}", f.display()))?
                }
                (None, None) => {
                    let mut b = Vec::new();
                    std::io::stdin().read_to_end(&mut b)?;
                    b
                }
            };
            let k: KvKey = client
                .floor()
                .project(&project)
                .kv()
                .put(&key, body, &content_type, ttl.map(|t| t as u64))
                .await
                .map_err(cli_error)?;
            if json {
                return print_json(&k);
            }
            println!("Stored {} ({})", k.key, size(k.size as u64));
        }
        KvCmd::Delete { project, key } => {
            client
                .floor()
                .project(&project)
                .kv()
                .delete(&key)
                .await
                .map_err(cli_error)?;
            println!("Deleted {key}");
        }
    }
    Ok(())
}

fn store_http() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("floor-cli/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

async fn upload(
    client: &Client,
    project: &str,
    file: &PathBuf,
    key: &str,
    content_type: Option<String>,
) -> anyhow::Result<BlobObject> {
    let http = store_http()?;
    let len = std::fs::metadata(file)
        .with_context(|| format!("reading {}", file.display()))?
        .len();
    let base = format!("/v1/projects/{project}/blobs");
    if len <= MULTIPART_OVER {
        let signed: SignedUrl = client
            .call(
                Method::POST,
                &format!("{base}/upload-url"),
                &UploadUrlRequest {
                    key: key.to_owned(),
                    size: Some(len),
                    content_type: content_type.clone(),
                    expires_in: Some(3600),
                },
            )
            .await?;
        let mut req = http.put(&signed.url).body(std::fs::read(file)?);
        for (k, v) in &signed.headers {
            req = req.header(k, v);
        }
        let res = req.send().await?;
        if !res.status().is_success() {
            bail!(
                "the store refused the upload: {} {}",
                res.status(),
                res.text().await.unwrap_or_default()
            );
        }
        return Ok(BlobObject {
            key: key.to_owned(),
            size: len,
            last_modified: None,
            etag: None,
        });
    }

    // Large file: multipart, one signed URL per part. An upload cut short is picked up where it
    // stopped: its id is kept in a note beside the credentials until it completes.
    let note = resume_note(project, key, file, len);
    let parts = len.div_ceil(PART_SIZE as u64);
    let numbers: Vec<u16> = (1..=parts)
        .map(u16::try_from)
        .collect::<Result<_, _>>()
        .context("file too large for 10,000 parts")?;
    // A remembered upload Floor no longer knows (finished, aborted, or forgotten after a week)
    // is dropped and the file starts over, once.
    let mut fresh_start = false;
    let mp = loop {
        let mut done: std::collections::HashSet<u16> = Default::default();
        let remembered = if fresh_start {
            None
        } else {
            note.as_ref().and_then(|p| std::fs::read_to_string(p).ok())
        };
        let resumed = match remembered {
            Some(upload_id) => {
                let upload_id = upload_id.trim().to_owned();
                let listed: anyhow::Result<Vec<UploadedPart>> = client
                    .call(
                        Method::POST,
                        &format!("{base}/multipart/parts"),
                        &MultipartRef {
                            key: key.to_owned(),
                            upload_id: upload_id.clone(),
                        },
                    )
                    .await;
                match listed {
                    Ok(parts) => {
                        done = parts.iter().map(|p| p.part_number).collect();
                        eprintln!("Resuming: {} parts are already up", done.len());
                        Some(Multipart {
                            key: key.to_owned(),
                            upload_id,
                            part_size: PART_SIZE as u64,
                            parts: u16::try_from(numbers.len()).unwrap_or(u16::MAX),
                        })
                    }
                    Err(_) => None,
                }
            }
            None => None,
        };
        let was_resumed = resumed.is_some();
        let mp: Multipart = match resumed {
            Some(mp) => mp,
            None => {
                let mp: Multipart = client
                    .call(
                        Method::POST,
                        &format!("{base}/multipart"),
                        &CreateMultipart {
                            key: key.to_owned(),
                            content_type: content_type.clone(),
                            size: Some(len),
                            part_size: Some(PART_SIZE as u64),
                        },
                    )
                    .await?;
                if let Some(p) = &note {
                    if let Some(dir) = p.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = std::fs::write(p, &mp.upload_id);
                }
                mp
            }
        };
        // Signed 1,000 at a time (Floor's limit per request); nothing to sign when every
        // part is already up.
        let todo: Vec<u16> = numbers
            .iter()
            .copied()
            .filter(|n| !done.contains(n))
            .collect();
        let mut gone = false;
        let mut f = std::fs::File::open(file)?;
        for batch in todo.chunks(1000) {
            let signed: anyhow::Result<SignedParts> = client
                .call(
                    Method::POST,
                    &format!("{base}/multipart/sign"),
                    &SignParts {
                        key: key.to_owned(),
                        upload_id: mp.upload_id.clone(),
                        part_numbers: batch.to_vec(),
                        expires_in: Some(24 * 3600),
                    },
                )
                .await;
            let signed = match signed {
                Ok(s) => s,
                Err(_) if was_resumed && !fresh_start => {
                    gone = true;
                    break;
                }
                Err(e) => return Err(e),
            };
            for part in &signed.parts {
                let mut buf = vec![0u8; PART_SIZE];
                std::io::Seek::seek(
                    &mut f,
                    std::io::SeekFrom::Start(u64::from(part.part_number - 1) * PART_SIZE as u64),
                )?;
                let n = read_full(&mut f, &mut buf)?;
                buf.truncate(n);
                let res = http.put(&part.url).body(buf).send().await?;
                if !res.status().is_success() {
                    bail!(
                        "part {} failed ({}); run the same command again to resume, or abort upload {}",
                        part.part_number,
                        res.status(),
                        mp.upload_id
                    );
                }
                eprint!("\rUploaded part {}/{}", part.part_number, parts);
            }
        }
        if gone {
            eprintln!("The upload being resumed is gone from Floor; starting over");
            if let Some(p) = &note {
                let _ = std::fs::remove_file(p);
            }
            fresh_start = true;
            continue;
        }
        break mp;
    };
    eprintln!();
    let done: BlobObject = client
        .call(
            Method::POST,
            &format!("{base}/multipart/complete"),
            &json!({ "key": key, "upload_id": mp.upload_id }),
        )
        .await?;
    if let Some(p) = &note {
        let _ = std::fs::remove_file(p);
    }
    Ok(done)
}

/// Where an unfinished multipart upload of this file to this key is remembered.
fn resume_note(project: &str, key: &str, file: &std::path::Path, len: u64) -> Option<PathBuf> {
    use sha2::Digest;
    let modified = std::fs::metadata(file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let id = sha2::Sha256::digest(
        format!("{project}\n{key}\n{}\n{len}\n{modified}", file.display()).as_bytes(),
    );
    let dir = dirs::config_dir()?.join("floor").join("uploads");
    Some(dir.join(hex::encode(&id[..12])))
}

fn read_full(f: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

pub async fn blob(client: &Client, cmd: BlobCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        BlobCmd::Info { scan } => {
            let s: BlobStore = if scan {
                client.post_empty("/v1/blobs/scan").await?
            } else {
                client.get("/v1/blobs").await?
            };
            if json {
                return print_json(&s);
            }
            if !s.configured {
                println!("Blob storage is off: floord has no data.blob settings");
                return Ok(());
            }
            println!(
                "{} · bucket {} · {}{}",
                s.provider,
                s.bucket,
                s.endpoint,
                if s.reachable { "" } else { " · UNREACHABLE" }
            );
            if let Some(e) = &s.error {
                println!("  {e}");
            }
            match (s.total_bytes, s.total_objects) {
                (Some(b), Some(o)) => println!("{} in {o} objects\n", size(b)),
                _ => println!("Usage not counted yet (floor blob info --scan)\n"),
            }
            let rows: Vec<[String; 4]> = s
                .prefixes
                .iter()
                .map(|p| {
                    [
                        format!("{}/", p.project),
                        p.bytes.map_or("—".into(), size),
                        p.objects.map_or("—".into(), |o| o.to_string()),
                        p.rules
                            .iter()
                            .map(|r| format!("{} after {} d", r.prefix, r.delete_after_days))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ]
                })
                .collect();
            print_table(["PREFIX", "SIZE", "OBJECTS", "LIFECYCLE"], &rows);
        }
        BlobCmd::Ls {
            project,
            prefix,
            limit,
        } => {
            let page: BlobPage = client
                .get(&format!(
                    "/v1/projects/{project}/blobs{}",
                    query(&[("prefix", prefix), ("limit", Some(limit.to_string()))])
                ))
                .await?;
            if json {
                return print_json(&page);
            }
            let rows: Vec<[String; 3]> = page
                .objects
                .iter()
                .map(|o| {
                    [
                        o.key.clone(),
                        size(o.size),
                        o.last_modified.clone().unwrap_or_default(),
                    ]
                })
                .collect();
            print_table(["KEY", "SIZE", "MODIFIED"], &rows);
            if page.next.is_some() {
                println!("… more; narrow with --prefix or raise --limit");
            }
        }
        BlobCmd::Put {
            project,
            file,
            key,
            content_type,
        } => {
            let key = match key {
                Some(k) => k,
                None => file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .context("give --key for this file")?
                    .to_owned(),
            };
            let o = upload(client, &project, &file, &key, content_type).await?;
            if json {
                return print_json(&o);
            }
            println!("Uploaded {project}/{} ({})", o.key, size(o.size));
        }
        BlobCmd::Get {
            project,
            key,
            output,
            force,
        } => {
            let signed: SignedUrl = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/blobs/download-url"),
                    &DownloadUrlRequest {
                        key: key.clone(),
                        expires_in: Some(3600),
                        filename: None,
                    },
                )
                .await?;
            let res = store_http()?.get(&signed.url).send().await?;
            if !res.status().is_success() {
                bail!("the store answered {}", res.status());
            }
            let bytes = res.bytes().await?;
            match output.as_deref().and_then(|p| p.to_str()) {
                Some("-") => std::io::stdout().write_all(&bytes)?,
                _ => {
                    // A name taken from the key never replaces a file already here.
                    let named_by_key = output.is_none();
                    let path = output.unwrap_or_else(|| PathBuf::from(local_name(&key)));
                    if named_by_key && !force && path.exists() {
                        bail!(
                            "{} is already here; pass --force to replace it, or -o to pick another name",
                            path.display()
                        );
                    }
                    std::fs::write(&path, &bytes)?;
                    println!("Saved {} ({})", path.display(), size(bytes.len() as u64));
                }
            }
        }
        BlobCmd::Url {
            project,
            key,
            expires_in,
        } => {
            let signed: SignedUrl = client
                .call(
                    Method::POST,
                    &format!("/v1/projects/{project}/blobs/download-url"),
                    &DownloadUrlRequest {
                        key,
                        expires_in: Some(expires_in),
                        filename: None,
                    },
                )
                .await?;
            if json {
                return print_json(&signed);
            }
            println!("{}", signed.url);
        }
        BlobCmd::Rm { project, key } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/blobs/objects/{}", path_key(&key)),
                    None,
                )
                .await?;
            println!("Deleted {project}/{key}");
        }
        BlobCmd::Rules {
            project,
            rules,
            clear,
        } => {
            let path = format!("/v1/projects/{project}/blob-rules");
            let current: Vec<BlobRule> = if clear || !rules.is_empty() {
                let parsed = rules
                    .iter()
                    .map(|r| {
                        let (prefix, days) = r
                            .rsplit_once('=')
                            .with_context(|| format!("{r:?} is not <prefix>=<days>"))?;
                        Ok(BlobRule {
                            prefix: prefix.to_owned(),
                            delete_after_days: days.parse().context("days must be a number")?,
                        })
                    })
                    .collect::<anyhow::Result<Vec<_>>>()?;
                client.call(Method::PUT, &path, &parsed).await?
            } else {
                client.get(&path).await?
            };
            if json {
                return print_json(&current);
            }
            if current.is_empty() {
                println!("No lifecycle rules: {project}'s objects are kept until deleted");
            }
            for r in current {
                println!(
                    "{project}/{}  delete after {} days",
                    r.prefix, r.delete_after_days
                );
            }
        }
    }
    Ok(())
}

/// The file name to save a key as in the current directory: its last part, with anything a
/// file system would read as a path or device (`\`, `:`, `..`) made harmless.
fn local_name(key: &str) -> String {
    let last = key.rsplit(['/', '\\']).next().unwrap_or_default();
    let name: String = last
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim_matches([' ', '.']);
    if name.is_empty() {
        return "download".to_owned();
    }
    // Windows keeps these names for devices, with any extension (`nul.txt` too).
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if device {
        format!("_{name}")
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod name_tests {
    #[test]
    fn local_names_stay_in_the_directory() {
        assert_eq!(super::local_name("photos/a.jpg"), "a.jpg");
        assert_eq!(super::local_name(r"x/..\..\evil.exe"), "evil.exe");
        assert_eq!(super::local_name("C:evil"), "C_evil");
        assert_eq!(super::local_name("dir/.."), "download");
        assert_eq!(super::local_name("dir/"), "download");
        assert_eq!(super::local_name("x/CON"), "_CON");
        assert_eq!(super::local_name("nul.txt"), "_nul.txt");
        assert_eq!(super::local_name("logs/com1.log"), "_com1.log");
        assert_eq!(super::local_name("console.log"), "console.log");
        assert_eq!(super::local_name("COM10"), "COM10");
    }
}
