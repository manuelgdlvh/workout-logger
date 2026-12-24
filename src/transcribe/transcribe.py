import io
import sys

from faster_whisper import WhisperModel

model_dir = sys.argv[1]
model = WhisperModel(model_dir, device="cpu", compute_type="int8", local_files_only=True)
segments, _ = model.transcribe(io.BytesIO(sys.stdin.buffer.read()), vad_filter=True)
lines = [segment.text.strip() for segment in segments if segment.text.strip()]
sys.stdout.buffer.write("\n".join(lines).encode("utf-8"))
