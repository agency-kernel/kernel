# Person segmentation model (modified)

`selfie_segmentation.tflite` cuts the person out of their camera picture, so the call can blur or replace what is
behind them (row k-call-controls, gap G-TRI-VBG-1). The page serves it itself: no model is fetched from elsewhere.

- **Source:** the npm package `@mediapipe/selfie_segmentation` 0.1.1675465747 (Google, Apache-2.0), file
  `selfie_segmentation.tflite`, integrity `sha512-IxYxNhwE5VwOm52L1yoFWYLP7q9Pd+NJjzOC5tlepfvEGaY3o9hslhUrx9BgseqdfZtKSDtd/4NfCSMjNzQalA==`, sha256 `8d13b7fae74af625c641226813616a2117bd6bca19eb3b75574621fc08557f27`.
- **Modified (Apache-2.0 section 4(b)):** MediaPipe Tasks' ImageSegmenter, which `@livekit/track-processors` runs,
  refuses this model as shipped ("Input tensor has type float32: it requires specifying NormalizationOptions
  metadata"). `add_metadata.py` adds that metadata and nothing else: input normalisation mean 0, std 255 (the model
  takes RGB scaled to 0..1) and one output label, `person`. The weights are unchanged. Result sha256 `e26a0a07fc05d807d631a872eb48a7545ce929dbcfeb56ac867accf9043d2f50`.
- **Rebuild:** in a Python 3.11 environment with `tflite-support==0.4.4`:
  `python add_metadata.py <the package's selfie_segmentation.tflite> selfie_segmentation.tflite`.
- **Licence:** Apache-2.0, text in `LICENSE`. The package ships no NOTICE file.
- **Why not the newer `selfie_segmenter.tflite`:** it is not published on npm, only in Google's model bucket, and
  the build fetches nothing from outside the lockfile. It is the processor's default and may cut out more cleanly; swapping it in needs only
  this file and its README.
