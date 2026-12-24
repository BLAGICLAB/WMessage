#!/usr/bin/env python3
"""生成 SenseVoice ASR 黄金特征向量 fixture（fbank / LFR / CMVN）。

用 numpy 按 SenseVoice/Kaldi 参数独立实现一遍特征链（不调用 Rust 代码），
对 10 条确定性合成音频算出期望特征，写入
`src-tauri/tests/fixtures/voice_asr_golden.json`，供 `voice::asr` 单测对拍。

fixture 不存 PCM：每条用例只存确定性合成参数（tones / lcg_noise）与长度，
Rust 测试按同一公式重建 PCM 再计算特征。改动 DSP 参数或公式时重新运行本脚本。
"""

from __future__ import annotations

import json
from pathlib import Path

import numpy as np

SAMPLE_RATE = 16000
FRAME_LENGTH = 400
FRAME_SHIFT = 160
FFT_SIZE = 512
POWER_BINS = FFT_SIZE // 2 + 1
MEL_BINS = 80
LOW_FREQ = np.float32(20.0)
HIGH_FREQ = np.float32(8000.0)
PREEMPH = np.float32(0.97)
LFR_WINDOW_SIZE = 7
LFR_WINDOW_SHIFT = 6
LFR_DIM = MEL_BINS * LFR_WINDOW_SIZE

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "src-tauri/tests/fixtures/voice_asr_golden.json"


def hz_to_mel(hz):
    return np.float32(1127.0) * np.log(np.float32(1.0) + np.asarray(hz, dtype=np.float32) / np.float32(700.0))


def mel_to_hz(mel):
    return np.float32(700.0) * (np.exp(np.asarray(mel, dtype=np.float32) / np.float32(1127.0)) - np.float32(1.0))


def build_mel_filterbank() -> np.ndarray:
    low_mel = hz_to_mel(LOW_FREQ)
    high_mel = hz_to_mel(HIGH_FREQ)
    mel_delta = (high_mel - low_mel) / np.float32(MEL_BINS + 1)
    bank = np.zeros((MEL_BINS, POWER_BINS), dtype=np.float32)
    freqs = np.arange(POWER_BINS, dtype=np.float32) * np.float32(SAMPLE_RATE) / np.float32(FFT_SIZE)
    for bin_idx in range(MEL_BINS):
        left = mel_to_hz(low_mel + np.float32(bin_idx) * mel_delta)
        center = mel_to_hz(low_mel + np.float32(bin_idx + 1) * mel_delta)
        right = mel_to_hz(low_mel + np.float32(bin_idx + 2) * mel_delta)
        inside = (freqs > left) & (freqs < right)
        rising = (freqs - left) / (center - left)
        falling = (right - freqs) / (right - center)
        bank[bin_idx] = np.where(inside, np.where(freqs <= center, rising, falling), np.float32(0.0)).astype(np.float32)
    return bank


def hamming_window() -> np.ndarray:
    idx = np.arange(FRAME_LENGTH, dtype=np.float32)
    arg = np.float32(2.0) * np.float32(np.pi) * idx / np.float32(FRAME_LENGTH - 1)
    return (np.float32(0.54) - np.float32(0.46) * np.cos(arg)).astype(np.float32)


def synth_pcm(case: dict) -> np.ndarray:
    length = int(case["len"])
    kind = case["kind"]
    if kind == "tones":
        dc = float(case.get("dc", 0.0))
        out = np.empty(length, dtype=np.int16)
        idx = np.arange(length, dtype=np.float64)
        for i in range(length):
            value = dc
            for comp in case["components"]:
                value += comp["amp"] * np.sin(2.0 * np.pi * comp["freq"] * idx[i] / SAMPLE_RATE + comp.get("phase", 0.0))
            value = np.trunc(value)
            out[i] = int(max(-32768.0, min(32767.0, value)))
        return out
    if kind == "lcg_noise":
        state = int(case["seed"]) & 0x7FFFFFFF
        out = np.empty(length, dtype=np.int16)
        for i in range(length):
            state = (state * 1103515245 + 12345) & 0x7FFFFFFF
            out[i] = int((state >> 15) & 0x7FFF) - 16384
        return out
    raise ValueError(f"unknown kind: {kind}")


def compute_fbank(pcm: np.ndarray, bank: np.ndarray, window: np.ndarray) -> np.ndarray:
    if len(pcm) < FRAME_LENGTH:
        return np.zeros((0, MEL_BINS), dtype=np.float32)
    frames = (len(pcm) - FRAME_LENGTH) // FRAME_SHIFT + 1
    feats = np.zeros((frames, MEL_BINS), dtype=np.float32)
    for fi in range(frames):
        start = fi * FRAME_SHIFT
        buf = pcm[start:start + FRAME_LENGTH].astype(np.float32)
        buf = buf - np.mean(buf, dtype=np.float32)
        orig = buf.copy()
        buf[1:] = orig[1:] - PREEMPH * orig[:-1]
        buf = buf * window
        padded = np.zeros(FFT_SIZE, dtype=np.float32)
        padded[:FRAME_LENGTH] = buf
        spec = np.fft.rfft(padded.astype(np.float64))
        power = (spec.real ** 2 + spec.imag ** 2).astype(np.float32)
        assert len(power) == POWER_BINS
        mel_energy = np.sum(power[np.newaxis, :] * bank, axis=1).astype(np.float32)
        feats[fi] = np.log(np.maximum(mel_energy, np.float32(1e-10))).astype(np.float32)
    return feats


def apply_lfr(input_feats: np.ndarray) -> np.ndarray:
    input_frames = input_feats.shape[0]
    if input_frames == 0:
        return np.zeros((0, LFR_DIM), dtype=np.float32)
    output_frames = 1 + (input_frames - 1) // LFR_WINDOW_SHIFT
    output = np.zeros((output_frames, LFR_DIM), dtype=np.float32)
    left_context = (LFR_WINDOW_SIZE - 1) // 2
    for i in range(output_frames):
        center = i * LFR_WINDOW_SHIFT
        left_padding = max(0, left_context - center)
        first_input = max(0, center - left_context)
        max_offset = input_frames - 1 - first_input
        for j in range(LFR_WINDOW_SIZE):
            if j >= left_padding:
                offset = j - left_padding
                frame_idx = input_frames - 1 if offset > max_offset else first_input + offset
            else:
                frame_idx = 0
            output[i, j * MEL_BINS:(j + 1) * MEL_BINS] = input_feats[frame_idx]
    return output


def apply_cmvn(features: np.ndarray, neg_mean: np.ndarray, inv_stddev: np.ndarray) -> np.ndarray:
    return ((features + neg_mean[np.newaxis, :]) * inv_stddev[np.newaxis, :]).astype(np.float32)


def round6(values) -> list:
    return [round(float(v), 6) for v in values]


def main() -> None:
    neg_mean = np.array([round(-0.5 + 0.01 * (d % 11), 6) for d in range(LFR_DIM)], dtype=np.float32)
    inv_stddev = np.array([round(0.75 + 0.05 * (d % 7), 6) for d in range(LFR_DIM)], dtype=np.float32)

    cases = [
        {"name": "tone_100hz_1frame", "kind": "tones", "len": 400, "components": [{"amp": 6000, "freq": 100}]},
        {"name": "tone_220hz_2frame", "kind": "tones", "len": 560, "components": [{"amp": 8000, "freq": 220}]},
        {"name": "twin_tone_440_880_3frame", "kind": "tones", "len": 720,
         "components": [{"amp": 5000, "freq": 440}, {"amp": 3000, "freq": 880}]},
        {"name": "quiet_1k_4frame", "kind": "tones", "len": 880, "components": [{"amp": 300, "freq": 1000}]},
        {"name": "dc_offset_330hz_5frame", "kind": "tones", "len": 1040, "dc": 1200,
         "components": [{"amp": 5000, "freq": 330}]},
        {"name": "noise_seed_42_6frame", "kind": "lcg_noise", "len": 1200, "seed": 42},
        {"name": "noise_seed_1337_7frame", "kind": "lcg_noise", "len": 1360, "seed": 1337},
        {"name": "tone_3k_8frame", "kind": "tones", "len": 1520, "components": [{"amp": 9000, "freq": 3000}]},
        {"name": "too_short_399", "kind": "tones", "len": 399, "components": [{"amp": 4000, "freq": 500}]},
        {"name": "two_tone_boundary_400", "kind": "tones", "len": 400,
         "components": [{"amp": 3000, "freq": 440, "phase": 0.3}, {"amp": 2000, "freq": 2000, "phase": 1.1}]},
    ]

    bank = build_mel_filterbank()
    window = hamming_window()
    out_cases = []
    for case in cases:
        pcm = synth_pcm(case)
        fbank = compute_fbank(pcm, bank, window)
        lfr = apply_lfr(fbank)
        cmvn = apply_cmvn(lfr, neg_mean, inv_stddev)
        entry = dict(case)
        entry["frame_count"] = int(fbank.shape[0])
        entry["lfr_frames"] = int(lfr.shape[0])
        entry["fbank"] = round6(fbank.reshape(-1))
        entry["lfr"] = round6(lfr.reshape(-1))
        entry["cmvn"] = round6(cmvn.reshape(-1))
        out_cases.append(entry)

    fixture = {
        "generator": "scripts/gen-voice-asr-golden.py",
        "sample_rate": SAMPLE_RATE,
        "frame_length": FRAME_LENGTH,
        "frame_shift": FRAME_SHIFT,
        "fft_size": FFT_SIZE,
        "mel_bins": MEL_BINS,
        "low_freq": 20.0,
        "high_freq": 8000.0,
        "preemph": 0.97,
        "window": "hamming",
        "lfr_window_size": LFR_WINDOW_SIZE,
        "lfr_window_shift": LFR_WINDOW_SHIFT,
        "neg_mean": round6(neg_mean),
        "inv_stddev": round6(inv_stddev),
        "cases": out_cases,
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(fixture, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes, {len(out_cases)} cases)")


if __name__ == "__main__":
    main()
