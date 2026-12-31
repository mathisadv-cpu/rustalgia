"""Adapte 4xNomos2_realplksr_dysample (fp16, 256x256) à DirectML.

Les opérations Tile, ScatterND et Add avec diffusion y sont mal calculées sur certaines cartes (lignes parasites toutes les
128 lignes, constaté sur une RX 9070 XT). On les remplace par des équivalents exacts :
- Tile répète chaque canal d'entrée 16 fois : une convolution 1x1 ;
- ScatterND remplace les 16 premiers canaux sur 64 : une découpe et un assemblage ;
- l'addition des coordonnées de la grille : les coordonnées deviennent deux canaux, sommés par une convolution 1x1.
Usage : python fix-plksr.py entree.onnx sortie.onnx
"""
import sys
import numpy as np
import onnx
from onnx import helper, numpy_helper

m = onnx.load(sys.argv[1])
g = m.graph
tile = next(n for n in g.node if n.op_type == "Tile")
unsq = next(n for n in g.node if n.output[0] == tile.input[0])
resh = next(n for n in g.node if tile.output[0] in n.input)
w = np.zeros((48, 3, 1, 1), np.float16)
for c in range(48):
    w[c, c // 16] = 1
g.initializer.append(numpy_helper.from_array(w, "repeat.weight"))
conv = helper.make_node("Conv", [unsq.input[0], "repeat.weight"], [resh.output[0]], name="repeat", kernel_shape=[1, 1])
nodes = [conv if n is resh else n for n in g.node if n is not tile and n is not unsq]
for name, v in (("rest.start", 16), ("rest.end", 64), ("rest.axis", 1)):
    g.initializer.append(numpy_helper.from_array(np.array([v], np.int64), name))
# Grille d'échantillonnage : 2 * (décalage + coordonnées) / 256 - 1.
by_name = {n.name: n for n in nodes}
offset, grid = by_name["/to_img/Add"].output[0], by_name["/to_img/Reshape_5"]
axis = (np.arange(256) + 0.5) * 2 / 256 - 1
xy = np.stack(np.meshgrid(axis, axis, indexing="xy"))[None].astype(np.float16)
w = np.zeros((128, 130, 1, 1), np.float16)
for c in range(128):
    w[c, c] = 2 / 256
    w[c, 128 + c // 64] = 1
g.initializer.append(numpy_helper.from_array(xy, "coords"))
g.initializer.append(numpy_helper.from_array(w, "coords.weight"))
at = nodes.index(grid)
nodes[at : at + 1] = [
    helper.make_node("Concat", [offset, "coords"], ["offset.coords"], name="offset.coords", axis=1),
    helper.make_node("Conv", ["offset.coords", "coords.weight"], [grid.output[0]], name="coords.sum", kernel_shape=[1, 1]),
]
out = []
for i, n in enumerate(nodes):
    if n.op_type == "ScatterND":
        rest = f"rest.{i}"
        out.append(helper.make_node("Slice", [n.input[0], "rest.start", "rest.end", "rest.axis"], [rest], name=rest))
        out.append(helper.make_node("Concat", [n.input[2], rest], [n.output[0]], name=f"join.{i}", axis=1))
    else:
        out.append(n)
# Retire ce qui ne sert plus.
while True:
    used = {i for n in out for i in n.input} | {o.name for o in g.output}
    kept = [n for n in out if any(o in used for o in n.output)]
    if len(kept) == len(out):
        break
    out = kept
del g.node[:]
g.node.extend(out)
weights = [i for i in g.initializer if i.name in used]
del g.initializer[:]
g.initializer.extend(weights)
onnx.checker.check_model(m)
onnx.save(m, sys.argv[2])
