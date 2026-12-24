"""Adds the image segmenter metadata MediaPipe Tasks asks for (input normalisation, one label) to a legacy selfie
segmentation model, which has none. Usage: add_metadata.py <model.tflite> <out.tflite>"""
import os, sys, tempfile
from tflite_support.metadata_writers import image_segmenter, writer_utils

src, out = sys.argv[1], sys.argv[2]
with tempfile.TemporaryDirectory() as d:
    labels = os.path.join(d, "labels.txt")
    with open(labels, "w") as f:
        f.write("person\n")
    # the legacy model takes RGB scaled to 0..1: (x - 0) / 255
    w = image_segmenter.MetadataWriter.create_for_inference(
        writer_utils.load_file(src), [0.0], [255.0], [labels])
    print(w.get_metadata_json()[:400])
    writer_utils.save_file(w.populate(), out)
