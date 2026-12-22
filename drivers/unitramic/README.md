# Pilote du micro « openAMP »

Pilote UnitraMic v0.2.0, non modifié :
https://github.com/unitra-ai/Unitra.Mic.Driver/releases/tag/v0.2.0
(`UnitraMic-signed-x64.zip`, SHA-256
`7fc659c744e2e8d4e783c138d363dc6ad967e9a059d3ee5dd9359305d9f51383`).

- Licence MIT : voir `LICENSE.txt` et `THIRD_PARTY_NOTICES.md`.
- Signé par « Microsoft Windows Hardware Compatibility Publisher », vérifié avec
  `signtool verify /kp /c virtualaudiodriver.cat VirtualAudioDriver.sys` (et le `.inf`).
- Ne pas toucher à ces fichiers, même pour un nom : la signature ne serait plus
  valable. Le nom « openAMP » est donné après l'installation, dans les propriétés du
  périphérique (`crates/openamp-app/src/driver.rs`).
