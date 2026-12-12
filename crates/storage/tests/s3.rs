#![allow(clippy::unwrap_used)]
//! Presigned uploads against a real S3-compatible service. CI starts
//! SeaweedFS and sets `TEXINK_TEST_S3_ENDPOINT`; see `.github/workflows/ci.yml`.

use std::time::Duration;

use bytes::Bytes;
use texink_config::{S3Config, StorageBackend, StorageConfig};
use texink_storage::{BlobHash, Storage};

fn storage() -> Option<Storage> {
    let endpoint = std::env::var("TEXINK_TEST_S3_ENDPOINT").ok()?;
    let config = StorageConfig {
        backend: StorageBackend::S3,
        local_path: Default::default(),
        s3: S3Config {
            bucket: std::env::var("TEXINK_TEST_S3_BUCKET").unwrap_or_else(|_| "texink".into()),
            region: "us-east-1".into(),
            endpoint: Some(endpoint),
            access_key_id: std::env::var("TEXINK_TEST_S3_KEY")
                .unwrap_or_else(|_| "texinkkey".into()),
            secret_access_key: std::env::var("TEXINK_TEST_S3_SECRET")
                .unwrap_or_else(|_| "texinksecret123".into()),
            force_path_style: true,
        },
    };
    Some(Storage::from_config(&config, "http://unused", b"unused").unwrap())
}

#[tokio::test]
async fn presigned_put_accepts_only_the_signed_content() {
    let Some(storage) = storage() else {
        eprintln!("TEXINK_TEST_S3_ENDPOINT is not set; the S3 suite runs in CI");
        return;
    };
    let client = reqwest::Client::new();
    let body = format!("texink presigned upload {}", std::process::id()).into_bytes();
    let hash = BlobHash::of(&body);
    let put = storage
        .presign_put(&hash, body.len() as u64, Duration::from_secs(300))
        .await
        .unwrap();

    let send = |data: Vec<u8>| {
        let mut request = client.put(&put.url).body(data);
        for (name, value) in &put.headers {
            if name != "content-length" {
                request = request.header(name, value);
            }
        }
        request.send()
    };

    // Different bytes under the same signed URL are refused.
    let tampered = send(b"something else entirely".to_vec()).await.unwrap();
    assert!(
        !tampered.status().is_success(),
        "tampered upload accepted: {}",
        tampered.status()
    );
    assert_eq!(storage.size(&hash).await.unwrap(), None);

    let ok = send(body.clone()).await.unwrap();
    assert!(
        ok.status().is_success(),
        "upload failed: {} {}",
        ok.status(),
        ok.text().await.unwrap()
    );
    assert_eq!(storage.size(&hash).await.unwrap(), Some(body.len() as u64));

    let get = storage
        .presign_get(&hash, Duration::from_secs(60))
        .await
        .unwrap();
    let downloaded = client
        .get(&get)
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(downloaded, Bytes::from(body));
    storage.delete(&hash).await.unwrap();
}
