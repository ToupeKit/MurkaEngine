# murka-audio test fixtures

Synthetic tones made for these tests (no third-party audio). Regenerate with:

```sh
python3 gen_tones.py .            # tone_mono.wav, tone_stereo.wav, src_half_second.wav
ffmpeg -y -i src_half_second.wav -c:a libvorbis -q:a 0 tone.ogg
ffmpeg -y -i src_half_second.wav -c:a libmp3lame -b:a 32k tone.mp3
rm src_half_second.wav
printf 'not a sound file\n' > broken.ogg
```

| File | Content |
|------|---------|
| `tone_mono.wav` | 0.1 s, 440 Hz sine at half amplitude, mono, 22050 Hz, 16 bit |
| `tone_stereo.wav` | 0.05 s, 440 Hz sine left and silence right, 44100 Hz, 16 bit |
| `tone.ogg` | 0.5 s, 440 Hz, mono, 22050 Hz, Vorbis quality 0 |
| `tone.mp3` | 0.5 s, 440 Hz, mono, 22050 Hz, MP3 32 kbit/s (with the ID3v2 tag ffmpeg writes) |
| `broken.ogg` | a text file with an `.ogg` name |
