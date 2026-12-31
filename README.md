<p align="center"><img src="assets/icon.png" width="96" alt=""></p>
<h1 align="center">Rustalgia</h1>
<p align="center">Photothèque et lecteur vidéo natifs pour Windows, écrits en Rust.</p>
<p align="center"><a href="https://github.com/mathisadv-cpu/rustalgia/releases/latest"><b>Télécharger pour Windows</b></a> · <a href="https://mathisadv-cpu.github.io/rustalgia/">Page du projet</a></p>

![Galerie](docs/img/galerie.webp)

Vos fichiers restent où ils sont : Rustalgia indexe vos dossiers, sans compte ni envoi en ligne. La seule connexion est la recherche de mises à jour sur GitHub, désactivable.

## Fonctions

**Galerie.** Chronologie avec réglette des années, dossiers, albums, favoris, souvenirs, archive, corbeille avec restauration, doublons exacts, import, tri, filtres et recherche par lieu, date, appareil, album ou nom.

**Photos.** Zoom, bande de vignettes, diaporama, informations EXIF, impression, fond d'écran, collage. Retouche (lumière, couleurs, cadrage, ambiances, dessin) toujours enregistrée dans une copie.

**Application par défaut.** Un bouton dans les paramètres ouvre la page de Rustalgia dans les réglages Windows, où l'on choisit les formats à lui confier (Windows réserve ce choix à l'utilisateur).

**Amélioration IA.** À activer dans les paramètres : Real-ESRGAN restaure et agrandit les photos sur votre PC, par la carte graphique (DirectML) ou, à défaut, le processeur. Bouton « Comparer » et export en grand.

**Vidéo.** Moteur mpv/FFmpeg : MKV, MP4, AVI, WebM, MOV, WMV, TS… Pistes vidéo, audio et sous-titres, sous-titres externes, décalages, chapitres, vitesse, boucle A-B, image par image, capture, flux réseau, reprise de lecture.

| Touche | Vidéo | Touche | Photo |
|---|---|---|---|
| Espace | lecture / pause | ← → | précédente / suivante |
| ← → | ±5 s (Maj ±1 s, Ctrl ±1 min) | I | amélioration IA |
| ↑ ↓, molette | volume | O (maintenir) | voir l'original |
| V, B | sous-titres, audio suivants | E | retoucher |
| G, H | décalage des sous-titres | S | favori |
| [ ], . , | vitesse, image par image | F | plein écran |

## Limites connues

- L'installateur n'est pas signé : Windows SmartScreen peut afficher un avertissement.
- HEIC et RAW passent par les codecs de Windows ; certains demandent une extension gratuite du Microsoft Store.
- Pas de reconnaissance de visages ni de synchronisation en ligne.
- L'IA reconstitue des détails plausibles : elle ne retrouve pas une information absente de la photo.

## Compiler

Rust stable, Visual Studio Build Tools et, pour l'installateur, Inno Setup 6.

```powershell
./scripts/fetch-deps.ps1   # libmpv, ONNX Runtime, DirectML
cargo run --release
./scripts/package.ps1      # dist/rustalgia-x.y.z-setup.exe
```

Pour publier : changer `version` dans `Cargo.toml`, puis pousser le tag `vX.Y.Z`. GitHub Actions fabrique l'installateur, que les applications installées récupèrent après contrôle de son empreinte SHA-256.

Code sous licence [MIT](LICENSE). Composants inclus : [THIRD-PARTY.md](THIRD-PARTY.md).
