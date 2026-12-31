# Composants tiers

Le code de Rustalgia est sous licence MIT. L'installateur contient aussi ces composants, sous leur propre licence :

| Composant | Usage | Licence | Source |
|---|---|---|---|
| libmpv (compilation LGPL) et FFmpeg | lecture vidéo | LGPL | [mpv, commit 26d96d4092](https://github.com/mpv-player/mpv/tree/26d96d4092), [recette de compilation](https://github.com/zhongfly/mpv-winbuild) |
| ONNX Runtime | moteur IA | MIT | [microsoft/onnxruntime](https://github.com/microsoft/onnxruntime) |
| DirectML | calcul sur carte graphique | [licence Microsoft](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License) | [NuGet](https://www.nuget.org/packages/Microsoft.AI.DirectML) |
| Real-ESRGAN, `realesr-general-x4v3` | amélioration des photos | BSD 3-Clause | [xinntao/Real-ESRGAN](https://github.com/xinntao/Real-ESRGAN) |
| Instrument Sans, Instrument Serif | polices | SIL OFL 1.1 | [Google Fonts](https://github.com/google/fonts) |
| Phosphor Icons | icônes | MIT | [phosphor-icons](https://github.com/phosphor-icons/core) |
| GeoNames, via `reverse_geocoder` | noms de lieux | CC BY | [geonames.org](https://www.geonames.org) |

`libmpv-2.dll` est chargée dynamiquement : vous pouvez la remplacer par votre propre compilation dans le dossier d'installation.

Le fichier ONNX a été converti depuis les poids officiels de Real-ESRGAN, en mélangeant à parts égales les variantes `general-x4v3` et `general-wdn-x4v3` pour garder plus de texture.
