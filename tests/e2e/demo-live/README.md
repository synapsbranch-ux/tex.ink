# Live demo video

A vertical (1080×1920) A-to-Z tour of TexInk, filmed on the live app
(app.tex.ink) with demo accounts, in the SynapsBranch "Legends of computing"
style: pixel titles, captions lit word by word, a narrator, music.

1. `node demo-live/seed.mjs`: prepares Ada's projects and her own OpenRouter
   key (typed off camera, from `OPENROUTER_API_KEY`).
2. `node demo-live/record.mjs [scene ...]`: films each scene into
   `demo-output/live/<scene>/` (JPEG frames from Chromium's screencast at 2×,
   plus camera marks). Re-run a single scene by name after a bad take.
3. `node demo-live/build.mjs --music <file.mp3>`: narrates `script.mjs` with
   OpenRouter text-to-speech (ElevenLabs v3, voice "jessica", cached in
   `demo-output/live/voice/`), times each take to its narration, draws the
   frames in Chromium and mixes the voice over the ducked music. Output:
   `demo-output/live/texink-demo.mp4` (vertical 1080×1920). Add `--landscape`
   for the 1920×1080 YouTube cut (`texink-demo-16x9.mp4`), or `--short` for the
   ~35 s vertical ad (`SHORT_SCENES` in `script.mjs`: take windows and camera
   moves; `texink-demo-short.mp4`). A scene's `cams` script the camera; by
   default it stays on the take's close-ups (`camera: 'free'` restores pull-backs).

Accounts come from `DEMO_USERS` (default
`/mnt/project-files/deploy/demo-users.json`: login, password, TOTP secret per
email). Never commit that file. Fonts in `assets/` are Jersey 10, Plus Jakarta
Sans and Space Mono (SIL Open Font License).

Scenes that need a service the server lacks are left out of `script.mjs`
(GitHub sync, Zotero and printing need their keys on the server).
