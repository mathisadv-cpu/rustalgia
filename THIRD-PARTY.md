# Composants tiers

Le code de Rustalgia est sous licence MIT. L'installateur contient aussi ces composants, sous leur propre licence :

| Composant | Usage | Licence | Source |
|---|---|---|---|
| libmpv (compilation LGPL) et FFmpeg | lecture vidéo | LGPL | [mpv, commit 26d96d4092](https://github.com/mpv-player/mpv/tree/26d96d4092), [recette de compilation](https://github.com/zhongfly/mpv-winbuild) |
| ONNX Runtime | moteur IA | MIT | [microsoft/onnxruntime](https://github.com/microsoft/onnxruntime) |
| DirectML | calcul sur carte graphique | [licence Microsoft](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License) | [NuGet](https://www.nuget.org/packages/Microsoft.AI.DirectML) |
| Real-ESRGAN, `realesr-general-x4v3` | amélioration des photos | BSD 3-Clause | [xinntao/Real-ESRGAN](https://github.com/xinntao/Real-ESRGAN) |
| 4xNomos2_realplksr_dysample, de Philip Hofmann | amélioration poussée des photos | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | [Phhofm/models](https://github.com/Phhofm/models/releases/tag/4xNomos2_realplksr_dysample) |
| ArtCNN C4F16 DS | amélioration des vidéos | MIT (texte en tête du shader) | [Artoriuz/ArtCNN](https://github.com/Artoriuz/ArtCNN) |
| Instrument Sans, Instrument Serif | polices | SIL OFL 1.1 | [Google Fonts](https://github.com/google/fonts) |
| Phosphor Icons | icônes | MIT | [phosphor-icons](https://github.com/phosphor-icons/core) |
| GeoNames, via `reverse_geocoder` | noms de lieux | CC BY | [geonames.org](https://www.geonames.org) |

`libmpv-2.dll` est chargée dynamiquement : vous pouvez la remplacer par votre propre compilation dans le dossier d'installation.

Le modèle 4xNomos2_realplksr_dysample a été modifié : passage en demi-précision et remplacement d'opérations mal calculées par DirectML ([scripts/fix-plksr.py](scripts/fix-plksr.py)). Le shader ArtCNN est activé aussi quand la vidéo n'est pas agrandie.

Le fichier ONNX de Real-ESRGAN a été converti depuis les poids officiels de Real-ESRGAN, en mélangeant à parts égales les variantes `general-x4v3` et `general-wdn-x4v3` pour garder plus de texture.
