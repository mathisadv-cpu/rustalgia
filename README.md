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

**Photos améliorées par IA.** À activer dans les paramètres. Le modèle « Poussé » (RealPLKSR) recrée la matière et agrandit jusqu'à 4× sans déformer ; le modèle « Rapide » (Real-ESRGAN) nettoie et affine. Tout se calcule sur votre PC, par la carte graphique (DirectML) ou, à défaut, le processeur avec le modèle rapide. Bouton « Comparer » et export en grand.

![À gauche une petite photo compressée agrandie normalement, à droite la même améliorée](docs/img/avant-apres.webp)

**Vidéos améliorées par IA.** Un petit réseau (ArtCNN) affine les contours et efface les défauts de compression pendant la lecture, jusqu'au 1440p. Il se coupe de lui-même si la carte graphique ne suit pas.

**Navigation.** Approchez la souris du bord gauche ou droit : une flèche apparaît pour passer à la photo ou à la vidéo voisine.

**Vidéo.** Moteur mpv/FFmpeg : MKV, MP4, AVI, WebM, MOV, WMV, TS… Pistes vidéo, audio et sous-titres, sous-titres externes, décalages, chapitres, vitesse, boucle A-B, image par image, capture, flux réseau, reprise de lecture.

| Touche | Vidéo | Touche | Photo |
|---|---|---|---|
| Espace | lecture / pause | ← → | précédente / suivante |
| ← → | ±5 s (Maj ±1 s, Ctrl ±1 min) | I | amélioration IA |
| ↑ ↓, molette | volume | O (maintenir) | voir l'original |
| V, B | sous-titres, audio suivants | E | retoucher |
| G, H | décalage des sous-titres | S | favori |
| [ ], . , | vitesse, image par image | F | plein écran |
| I | amélioration IA | | |

## Face à Microsoft Photos

La même photo ouverte dans les deux applications, à la même taille de fenêtre, sur le même PC :

| | Rustalgia | Microsoft Photos |
|---|---|---|
| Mémoire vive propre à l'application | **131 Mo** | 219 Mo |
| Mémoire vive, bibliothèques partagées comprises | **163 Mo** | 405 Mo |
| Mémoire de la carte graphique | 332 Mo | **204 Mo** |
| Place sur le disque | **environ 190 Mo** | 881 Mo |
| Lecteur vidéo complet (pistes, sous-titres, chapitres) | oui | non |
| IA pendant la lecture des vidéos | oui | non |

<sub>Médiane de trois ouvertures, IA désactivée, Windows 11, Radeon RX 9070 XT, Rustalgia 0.1.3 et Photos 2026.11090. La mémoire graphique est plus élevée parce que Rustalgia garde les photos voisines en pleine définition pour passer de l'une à l'autre sans attente. L'IA, quand elle est active, demande plus de mémoire.</sub>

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
