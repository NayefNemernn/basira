# Works out a 512 -> 128 projection (PCA) from fingerprints of public faces, and builds an ONNX
# file that takes Basira's usual input (1x3x112x112, red-green-blue, 0 to 255) and gives 128
# numbers, so Basira can use it in place of SFace without other changes.
# usage: squeeze.py MODEL.onnx PRINTS.bin PEOPLE.bin OUT.onnx [train share of people]
import sys, numpy as np, onnx
from onnx import helper, numpy_helper, TensorProto
model_file, prints_file, people_file, out = sys.argv[1:5]
people = np.fromfile(people_file, dtype="<i8")
x = np.fromfile(prints_file, dtype="<f4").reshape(len(people), -1)
x /= np.linalg.norm(x, axis=1, keepdims=True)
# Learn only from the first half of the people, so the test can use the other half.
train = people < np.median(np.unique(people))
mu = x[train].mean(axis=0)
_, s, vt = np.linalg.svd(x[train] - mu, full_matrices=False)
w = vt[:128].T.astype(np.float32)
print("share of variation kept:", float((s[:128] ** 2).sum() / (s ** 2).sum()))
np.save(out + ".proj.npy", np.concatenate([mu[None, :], w.T]).astype(np.float32))

m = onnx.load(model_file)
g = m.graph
old_in, old_out = g.input[0].name, g.output[0].name
# Rename the old input inside the graph, and feed it from the new one.
for n in g.node:
    n.input[:] = ["centred" if i == old_in else i for i in n.input]
inits = [
    numpy_helper.from_array(np.array(127.5, dtype=np.float32), "half"),
    numpy_helper.from_array(mu.astype(np.float32), "mu"),
    numpy_helper.from_array(w, "w"),
]
pre = [helper.make_node("Sub", ["raw", "half"], ["shifted"]), helper.make_node("Div", ["shifted", "half"], ["centred"])]
post = [
    helper.make_node("ReduceL2", [old_out], ["len"], keepdims=1),
    helper.make_node("Div", [old_out, "len"], ["unit"]),
    helper.make_node("Sub", ["unit", "mu"], ["moved"]),
    helper.make_node("MatMul", ["moved", "w"], ["print128"]),
]
nodes = pre + list(g.node) + post
new_in = helper.make_tensor_value_info("raw", TensorProto.FLOAT, [1, 3, 112, 112])
new_out = helper.make_tensor_value_info("print128", TensorProto.FLOAT, [1, 128])
graph = helper.make_graph(nodes, g.name, [new_in], [new_out], list(g.initializer) + inits)
m2 = helper.make_model(graph, opset_imports=m.opset_import, producer_name="basira")
m2.ir_version = m.ir_version
onnx.checker.check_model(m2)
onnx.save(m2, out)
print("saved", out)
