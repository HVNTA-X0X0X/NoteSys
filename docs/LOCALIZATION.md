# NoteSys Localization Architecture & Style Guide

NoteSys supports **57 BCP-47 regional locales across 50 languages** with automatic OS system language detection, CLDR cardinal plural rules, regional number/date formatting, RTL layout mirroring, and `.notesysnote` language metadata.

## 1. Brand Tone & Register Guide
- **Tone:** Calm, modern, direct, and purposeful.
- **Formality:**
  - German (`de-DE`, `de-CH`), French (`fr-FR`, `fr-CA`), Spanish (`es-ES`, `es-MX`, `es-419`): neutral infinitives for actions (`Speichern`, `Enregistrer`, `Guardar`) and clear helper copy.
  - Swiss German (`de-CH`): **strictly zero `ß`** (`ss` everywhere; unit-tested in `src/i18n/mod.rs`), Swiss apostrophe thousands separator (`1'000.50`), `DD.MM.YYYY`.
  - Japanese (`ja`) & Korean (`ko`): polite desktop UI conventions.
  - Chinese: distinct Mainland Simplified (`zh-CN`), Taiwan Traditional (`zh-TW`), and Hong Kong Traditional (`zh-HK`) terminology.
  - English: `en-US` (`Favorites`, `Trash`, `MM/DD/YYYY`) vs `en-GB` (`Favourites`, `Bin`, `DD/MM/YYYY`).

## 2. Locked Glossary (Termbase)
- **NoteSys / Notesy / `.notesysnote` / `.notes`:** Never translate product or file-extension names.
- **Library / Documents / Knowledge / Study Decks / Focus Flight / Settings:** Keep top-level workspace names concise and consistent across sidebar, Command Palette, and Settings.
- **No string concatenation:** Define full-sentence templates with named placeholders (`{count}`, `{title}`) in `src/i18n/catalog.rs`.

## 3. RTL & Tall-Script Layout Rules
- RTL locales (`ar`, `he`, `ur`, `fa`) automatically mirror the Library sidebar to the right edge and flip directional navigation chevrons while keeping numbers and media playback controls LTR.
- Non-Latin locales load native Windows 11 / Linux fallback fonts on demand.

## 4. Testing Any Locale Instantly (LQA)
```powershell
$env:NOTESYS_LANG = "de-CH"; cargo run --release
$env:NOTESYS_LANG = "ar";    cargo run --release
$env:NOTESYS_LANG = "ja";    cargo run --release
```
