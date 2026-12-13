//! Encrypted database backups: `pg_dump` in custom format, encrypted in
//! frames with AES-256-GCM, stored in `backup.storage`.
//!
//! File layout: `TXBK`, a version byte, a 7-byte random nonce prefix, then
//! frames of `u32 length (big endian) || ciphertext`. Frame `i` uses the
//! nonce `prefix || i (u32 BE) || last` where `last` is 1 only on the final
//! frame, so a cut-off or reordered file fails to decrypt (the STREAM
//! construction). The header is the associated data of every frame.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::StreamExt;
use object_store::path::Path as ObjectPath;
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use texink_config::Config;
use time::OffsetDateTime;

const MAGIC: &[u8; 4] = b"TXBK";
const VERSION: u8 = 1;
const PREFIX_LEN: usize = 7;
const HEADER_LEN: usize = 4 + 1 + PREFIX_LEN;
const CHUNK: usize = 1 << 20;
const TAG: usize = 16;
const DIR: &str = "backups";

pub struct Backups {
    store: Arc<dyn ObjectStore>,
    cipher: Aes256Gcm,
    config: texink_config::BackupConfig,
    database_url: String,
}

/// One stored backup.
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub at: OffsetDateTime,
}

impl Backups {
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        let key = STANDARD
            .decode(config.backup.key.trim())
            .ok()
            .filter(|k| k.len() == 32)
            .context("backup.key must be 32 bytes encoded in base64")?;
        Ok(Self {
            store: texink_storage::Storage::object_store(&config.backup.storage)
                .context("opening the backup storage")?,
            cipher: cipher(&key)?,
            config: config.backup.clone(),
            database_url: config.database.url.clone(),
        })
    }

    /// Dumps the database, encrypts it and uploads it. Returns its name.
    pub async fn create(&self) -> anyhow::Result<String> {
        let now = OffsetDateTime::now_utc();
        let name = format!(
            "texink-{:04}{:02}{:02}T{:02}{:02}{:02}Z.dump.enc",
            now.year(),
            u8::from(now.month()),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        );
        let sealed = tempfile::NamedTempFile::new()?;
        let pg_dump = self.config.pg_dump.clone();
        let url = self.database_url.clone();
        let cipher = self.cipher.clone();
        let path = sealed.path().to_owned();
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let mut child = Command::new(&pg_dump)
                .args([
                    "--format=custom",
                    "--no-owner",
                    "--no-privileges",
                    "--dbname",
                ])
                .arg(&url)
                .stdout(Stdio::piped())
                .spawn()
                .with_context(|| format!("starting {}", pg_dump.display()))?;
            let stdout = child.stdout.take().context("pg_dump output")?;
            let out = std::fs::File::create(&path)?;
            encrypt(&cipher, stdout, std::io::BufWriter::new(out))?;
            let status = child.wait()?;
            if !status.success() {
                bail!("pg_dump failed: {status}");
            }
            Ok(())
        })
        .await??;
        self.upload(sealed.path(), &name).await?;
        Ok(name)
    }

    async fn upload(&self, file: &Path, name: &str) -> anyhow::Result<()> {
        let location = ObjectPath::from(format!("{DIR}/{name}"));
        let mut upload = self.store.put_multipart(&location).await?;
        let mut reader = std::fs::File::open(file)?;
        let mut buffer = vec![0u8; 8 * CHUNK];
        let result: anyhow::Result<()> = async {
            loop {
                let n = read_full(&mut reader, &mut buffer)?;
                if n == 0 {
                    break;
                }
                upload
                    .put_part(PutPayload::from(buffer[..n].to_vec()))
                    .await?;
            }
            upload.complete().await?;
            Ok(())
        }
        .await;
        if result.is_err() {
            let _ = upload.abort().await;
        }
        result
    }

    /// Backups, oldest first.
    pub async fn list(&self) -> anyhow::Result<Vec<Entry>> {
        let prefix = ObjectPath::from(DIR);
        let mut items = Vec::new();
        let mut listing = self.store.list(Some(&prefix));
        while let Some(meta) = listing.next().await {
            let meta = meta?;
            let Some(name) = meta.location.filename() else {
                continue;
            };
            if !name.ends_with(".dump.enc") {
                continue;
            }
            items.push(Entry {
                name: name.to_owned(),
                size: meta.size,
                at: OffsetDateTime::from_unix_timestamp(meta.last_modified.timestamp())?,
            });
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(items)
    }

    /// Downloads and decrypts `name` into a temporary file.
    async fn fetch(&self, name: &str) -> anyhow::Result<tempfile::NamedTempFile> {
        if name.contains('/') || !name.ends_with(".dump.enc") {
            bail!("not a backup name: {name}");
        }
        let sealed = tempfile::NamedTempFile::new()?;
        {
            let mut out = std::fs::File::create(sealed.path())?;
            let mut stream = self
                .store
                .get(&ObjectPath::from(format!("{DIR}/{name}")))
                .await
                .with_context(|| format!("no backup named {name}"))?
                .into_stream();
            while let Some(chunk) = stream.next().await {
                out.write_all(&chunk?)?;
            }
        }
        let plain = tempfile::NamedTempFile::new()?;
        let cipher = self.cipher.clone();
        let (from, to) = (sealed.path().to_owned(), plain.path().to_owned());
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            let input = std::io::BufReader::new(std::fs::File::open(from)?);
            let output = std::io::BufWriter::new(std::fs::File::create(to)?);
            decrypt(&cipher, input, output)
        })
        .await??;
        Ok(plain)
    }

    /// Decrypts `name` and checks `pg_restore` can read it. Returns the
    /// number of entries in its table of contents.
    pub async fn verify(&self, name: &str) -> anyhow::Result<usize> {
        let plain = self.fetch(name).await?;
        let output = Command::new(&self.config.pg_restore)
            .arg("--list")
            .arg(plain.path())
            .output()
            .with_context(|| format!("starting {}", self.config.pg_restore.display()))?;
        if !output.status.success() {
            bail!(
                "pg_restore could not read the backup: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|l| !l.starts_with(';') && !l.trim().is_empty())
            .count())
    }

    /// Restores `name` into the database at `target`, replacing what is there.
    pub async fn restore(&self, name: &str, target: &str) -> anyhow::Result<()> {
        let plain = self.fetch(name).await?;
        let status = Command::new(&self.config.pg_restore)
            .args([
                "--clean",
                "--if-exists",
                "--no-owner",
                "--no-privileges",
                "--single-transaction",
                "--exit-on-error",
                "--dbname",
            ])
            .arg(target)
            .arg(plain.path())
            .status()
            .with_context(|| format!("starting {}", self.config.pg_restore.display()))?;
        if !status.success() {
            bail!("pg_restore failed: {status}");
        }
        Ok(())
    }

    /// Removes backups older than `backup.keep_days`, always keeping the
    /// newest one. Returns the names removed.
    pub async fn prune(&self) -> anyhow::Result<Vec<String>> {
        let cutoff =
            OffsetDateTime::now_utc() - time::Duration::days(i64::from(self.config.keep_days));
        let items = self.list().await?;
        let keep_last = items.last().map(|e| e.name.clone());
        let mut removed = Vec::new();
        for item in items {
            if item.at < cutoff && Some(&item.name) != keep_last.as_ref() {
                self.store
                    .delete(&ObjectPath::from(format!("{DIR}/{}", item.name)))
                    .await?;
                removed.push(item.name);
            }
        }
        Ok(removed)
    }
}

fn cipher(key: &[u8]) -> anyhow::Result<Aes256Gcm> {
    Aes256Gcm::new_from_slice(key).map_err(|_| anyhow::anyhow!("backup key must be 32 bytes"))
}

fn nonce(
    prefix: &[u8; PREFIX_LEN],
    counter: u32,
    last: bool,
) -> Nonce<aes_gcm::aes::cipher::consts::U12> {
    let mut n = [0u8; 12];
    n[..PREFIX_LEN].copy_from_slice(prefix);
    n[PREFIX_LEN..PREFIX_LEN + 4].copy_from_slice(&counter.to_be_bytes());
    n[11] = u8::from(last);
    Nonce::from(n)
}

/// Fills `buf` as far as the reader allows; returns the bytes read.
fn read_full(reader: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// Encrypts everything `input` yields into `output`.
pub fn encrypt(
    cipher: &Aes256Gcm,
    mut input: impl Read,
    mut output: impl Write,
) -> anyhow::Result<()> {
    let mut prefix = [0u8; PREFIX_LEN];
    getrandom::fill(&mut prefix).map_err(|e| anyhow::anyhow!("no random bytes: {e}"))?;
    let mut header = Vec::with_capacity(HEADER_LEN);
    header.extend_from_slice(MAGIC);
    header.push(VERSION);
    header.extend_from_slice(&prefix);
    output.write_all(&header)?;
    let mut current = vec![0u8; CHUNK];
    let mut next = vec![0u8; CHUNK];
    let mut len = read_full(&mut input, &mut current)?;
    let mut counter: u32 = 0;
    loop {
        // Read ahead one chunk to know whether this one is the last.
        let next_len = if len == CHUNK {
            read_full(&mut input, &mut next)?
        } else {
            0
        };
        let last = next_len == 0;
        let sealed = cipher
            .encrypt(
                &nonce(&prefix, counter, last),
                Payload {
                    msg: &current[..len],
                    aad: &header,
                },
            )
            .map_err(|_| anyhow::anyhow!("encryption failed"))?;
        output.write_all(&u32::try_from(sealed.len())?.to_be_bytes())?;
        output.write_all(&sealed)?;
        if last {
            break;
        }
        std::mem::swap(&mut current, &mut next);
        len = next_len;
        counter = counter.checked_add(1).context("backup too large")?;
    }
    output.flush()?;
    Ok(())
}

/// Decrypts a backup written by [`encrypt`]; fails on any change, cut or
/// wrong key.
pub fn decrypt(
    cipher: &Aes256Gcm,
    mut input: impl Read,
    mut output: impl Write,
) -> anyhow::Result<()> {
    let mut header = [0u8; HEADER_LEN];
    input
        .read_exact(&mut header)
        .context("not a TexInk backup")?;
    if &header[..4] != MAGIC || header[4] != VERSION {
        bail!("not a TexInk backup (or a newer format)");
    }
    let mut prefix = [0u8; PREFIX_LEN];
    prefix.copy_from_slice(&header[5..]);
    let mut counter: u32 = 0;
    loop {
        let mut len = [0u8; 4];
        input
            .read_exact(&mut len)
            .context("the backup is cut off")?;
        let len = u32::from_be_bytes(len) as usize;
        if !(TAG..=CHUNK + TAG).contains(&len) {
            bail!("the backup is damaged");
        }
        let mut sealed = vec![0u8; len];
        input
            .read_exact(&mut sealed)
            .context("the backup is cut off")?;
        let open = |last| {
            cipher.decrypt(
                &nonce(&prefix, counter, last),
                Payload {
                    msg: &sealed,
                    aad: &header,
                },
            )
        };
        if let Ok(plain) = open(false) {
            output.write_all(&plain)?;
            counter = counter.checked_add(1).context("the backup is damaged")?;
            continue;
        }
        let plain =
            open(true).map_err(|_| anyhow::anyhow!("the backup is damaged or the key is wrong"))?;
        output.write_all(&plain)?;
        let mut rest = [0u8; 1];
        if input.read(&mut rest)? != 0 {
            bail!("the backup has data after its end");
        }
        output.flush()?;
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn round_trip(data: &[u8]) -> Vec<u8> {
        let c = cipher(&[9u8; 32]).unwrap();
        let mut sealed = Vec::new();
        encrypt(&c, data, &mut sealed).unwrap();
        let mut plain = Vec::new();
        decrypt(&c, sealed.as_slice(), &mut plain).unwrap();
        plain
    }

    #[test]
    fn round_trips_any_size() {
        for size in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK] {
            let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
            assert_eq!(round_trip(&data), data, "size {size}");
        }
    }

    #[test]
    fn refuses_tampering_cuts_and_wrong_keys() {
        let c = cipher(&[9u8; 32]).unwrap();
        let data = vec![7u8; 2 * CHUNK + 10];
        let mut sealed = Vec::new();
        encrypt(&c, data.as_slice(), &mut sealed).unwrap();
        let mut out = Vec::new();

        let mut flipped = sealed.clone();
        flipped[HEADER_LEN + 100] ^= 1;
        assert!(decrypt(&c, flipped.as_slice(), &mut out).is_err());

        // Dropping the last frame leaves a file that ends on a non-final frame.
        let first_two = HEADER_LEN + 2 * (4 + CHUNK + TAG);
        assert!(decrypt(&c, &sealed[..first_two], &mut out).is_err());

        let other = cipher(&[8u8; 32]).unwrap();
        assert!(decrypt(&other, sealed.as_slice(), &mut out).is_err());
        assert!(!sealed.windows(64).any(|w| w == &data[..64]));
    }
}
