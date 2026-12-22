# Converts the official EdgeFace checkpoints to ONNX files with input 1x3x112x112, and saves
# one input and the PyTorch answer, so the ONNX file can be checked from Rust.
import sys, torch
repo, out = sys.argv[1], sys.argv[2]
sys.path.insert(0, repo)
from backbones import get_model
torch.manual_seed(1)
x = torch.rand(1, 3, 112, 112) * 2 - 1
x.numpy().astype("<f4").tofile(f"{out}/check_input.bin")
for name, file in [("edgeface_base", "edgeface_base"), ("edgeface_s_gamma_05", "edgeface_s")]:
    m = get_model(name)
    m.load_state_dict(torch.load(f"{repo}/checkpoints/{name}.pt", map_location="cpu"))
    m.eval()
    with torch.no_grad():
        want = m(x)
    torch.onnx.export(m, x, f"{out}/{file}.onnx", input_names=["input"], output_names=["print"], opset_version=17, dynamo=False)
    want.numpy().astype("<f4").tofile(f"{out}/check_{file}.bin")
    print(file, "output", tuple(want.shape))
