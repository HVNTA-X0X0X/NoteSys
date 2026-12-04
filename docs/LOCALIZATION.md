# NoteSys Localization Architecture & Style Guide

NoteSys supports **57 BCP-47 regional locales across 50 languages** with automatic OS system language detection, CLDR cardinal plural rules, regional number/date formatting, RTL layout mirroring, and `.notesysnote` language metadata.

## 1. Brand Tone & Register Guide
- **Tone:** Calm, modern, respectful, and direct (matching Apple / Swiss-minimalist desktop apps).
- **Formality:**
  - German (`de-DE`, `de-CH`), French (`fr-FR`, `fr-CA`), Spanish (`es-ES`, `es-MX`, `es-419`): neutral infinitives for actions (`Speichern`, `Enregistrer`, `Guardar`) and polite/neutral phrasing in helper copy.
  - Swiss German (`de-CH`): **strictly zero `ß`** (`ss` everywhere; unit-tested in `src/i18n/mod.rs`), Swiss apostrophe thousands separator (`1'000.50`), `DD.MM.YYYY`.
  - Japanese (`ja`) & Korean (`ko`): polite desu/masu & 해요체/하십시오체 desktop UI conventions.
  - Chinese: distinct Mainland Simplified (`zh-CN`), Taiwan Traditional (`zh-TW`), and Hong Kong Traditional (`zh-HK`) terminology.
  - English: `en-US` (`Favorites`, `Trash`, `MM/DD/YYYY`) vs `en-GB` (`Favourites`, `Bin`, `DD/MM/YYYY`).

## 2. Locked Glossary (Termbase)
- **NoteSys / Notesy / `.notesysnote`:** Never translate product/file-extension names.
- **Knowledge / Studio / Document / Table / Present / Magazine / Software / Reader:** Keep workspace names concise and consistent across sidebar, Command Palette, and Settings.
- **No string concatenation:** Always define full-sentence templates with named placeholders (`{count}`, `{title}`) in `src/i18n/catalog.rs`.

## 3. RTL & Tall-Script Layout Rules
- RTL locales (`ar`, `he`, `ur`, `fa`) automatically mirror the Library sidebar to the right edge and flip directional navigation chevrons (`›` instead of `‹`), while keeping numbers and media playback controls LTR.
- Non-Latin locales automatically load native Windows 11 / Linux fallback fonts (`Nirmala.ttc`, `msjh.ttc`, `msyh.ttc`, `YuGothM.ttc`, `malgun.ttf`, `leelawui.ttf`, `ebrima.ttf`, `segoeui.ttf`, `Noto Sans*`) on demand.

## 4. Testing Any Locale Instantly (LQA)
```powershell
$env:NOTESYS_LANG = "de-CH"; cargo run --release
$env:NOTESYS_LANG = "ar";    cargo run --release
$env:NOTESYS_LANG = "ja";    cargo run --release
```
