//! Offline WAV processor, synthetic test-signal generator, and DSP benchmark CLI.

use clap::{Parser, Subcommand, ValueEnum};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use yelloud_dsp::math::db_to_linear;
use yelloud_dsp::presets::Preset;
use yelloud_dsp::{BoosterEngine, BoosterParams};
use std::f32::consts::PI;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "yelloud-cli", about = "Yelloud offline DSP processor & benchmark")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum CliPreset {
    Clean,
    Laptop,
    Movie,
    Voice,
    Pure,
}

impl From<CliPreset> for Preset {
    fn from(value: CliPreset) -> Self {
        match value {
            CliPreset::Clean => Preset::CleanBoost,
            CliPreset::Laptop => Preset::LaptopSpeakers,
            CliPreset::Movie => Preset::MovieNight,
            CliPreset::Voice => Preset::VoiceMeetings,
            CliPreset::Pure => Preset::PureUnity,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Process a WAV file through yelloud-dsp and report LUFS / True-Peak / CPU metrics
    Process {
        #[arg(short, long)]
        input: PathBuf,
        #[arg(short, long)]
        output: PathBuf,
        #[arg(short, long, default_value_t = 300.0)]
        volume: f32,
        #[arg(short, long, value_enum, default_value_t = CliPreset::Clean)]
        preset: CliPreset,
        #[arg(long, default_value_t = -0.5)]
        ceiling: f32,
    },
    /// Generate a synthetic multi-dynamic test WAV and run a boost benchmark
    Bench {
        #[arg(short, long, default_value_t = 350.0)]
        volume: f32,
        #[arg(short, long, value_enum, default_value_t = CliPreset::Laptop)]
        preset: CliPreset,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Process {
            input,
            output,
            volume,
            preset,
            ceiling,
        } => run_process(input, output, volume, preset.into(), ceiling)?,
        Commands::Bench { volume, preset } => run_bench(volume, preset.into()),
    }
    Ok(())
}

fn validate_wav_spec(spec: WavSpec) -> Result<(), Box<dyn std::error::Error>> {
    if spec.channels != 1 && spec.channels != 2 {
        return Err("Only mono (1ch) and stereo (2ch) WAV files are supported".into());
    }
    if !(8_000..=384_000).contains(&spec.sample_rate) {
        return Err(
            format!("Unsupported sample rate {} Hz (expected 8000..=384000)", spec.sample_rate)
                .into(),
        );
    }
    match spec.sample_format {
        SampleFormat::Float if spec.bits_per_sample == 32 => Ok(()),
        SampleFormat::Int if matches!(spec.bits_per_sample, 8 | 16 | 24 | 32) => Ok(()),
        _ => Err(format!(
            "Unsupported WAV sample format {:?} ({} bits)",
            spec.sample_format, spec.bits_per_sample
        )
        .into()),
    }
}

fn run_process(
    input: PathBuf,
    output: PathBuf,
    volume: f32,
    preset: Preset,
    ceiling: f32,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut reader = WavReader::open(&input)?;
    let spec = reader.spec();
    validate_wav_spec(spec)?;
    let channels = spec.channels as usize;

    let mut engine = BoosterEngine::new(spec.sample_rate as f64, 2);
    engine.apply_params(BoosterParams {
        volume_percent: volume,
        preset,
        bypass: false,
        ceiling_dbtp: ceiling,
        ..Default::default()
    });

    let out_spec = WavSpec {
        channels: 2,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut writer = WavWriter::create(&output, out_spec)?;

    const CHUNK_FRAMES: usize = 4096;
    let mut stereo_chunk = Vec::with_capacity(CHUNK_FRAMES * 2);
    let mut total_frames: u64 = 0;
    let mut dsp_elapsed = std::time::Duration::ZERO;

    let mut flush_chunk = |chunk: &mut Vec<f32>| -> Result<(), Box<dyn std::error::Error>> {
        if chunk.is_empty() {
            return Ok(());
        }
        let t0 = Instant::now();
        engine.process(chunk);
        dsp_elapsed += t0.elapsed();
        for &s in chunk.iter() {
            writer.write_sample(s)?;
        }
        total_frames += (chunk.len() / 2) as u64;
        chunk.clear();
        Ok(())
    };

    match spec.sample_format {
        SampleFormat::Float => {
            let mut iter = reader.samples::<f32>();
            while let Some(sample) = iter.next() {
                let s0 = sample?;
                if channels == 1 {
                    stereo_chunk.push(s0);
                    stereo_chunk.push(s0);
                } else if let Some(s1) = iter.next() {
                    stereo_chunk.push(s0);
                    stereo_chunk.push(s1?);
                }
                if stereo_chunk.len() >= CHUNK_FRAMES * 2 {
                    flush_chunk(&mut stereo_chunk)?;
                }
            }
        }
        SampleFormat::Int => {
            let max_val = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            let mut iter = reader.samples::<i32>();
            while let Some(sample) = iter.next() {
                let s0 = (sample? as f32) / max_val;
                if channels == 1 {
                    stereo_chunk.push(s0);
                    stereo_chunk.push(s0);
                } else if let Some(s1) = iter.next() {
                    stereo_chunk.push(s0);
                    stereo_chunk.push((s1? as f32) / max_val);
                }
                if stereo_chunk.len() >= CHUNK_FRAMES * 2 {
                    flush_chunk(&mut stereo_chunk)?;
                }
            }
        }
    }
    flush_chunk(&mut stereo_chunk)?;
    writer.finalize()?;

    let meters = engine.meters();
    let audio_secs = (total_frames as f64 / spec.sample_rate as f64).max(f64::EPSILON);
    let elapsed = dsp_elapsed;
    let cpu_pct = (elapsed.as_secs_f64() / audio_secs) * 100.0;

    println!("Processed {:.2}s audio in {:.2}ms ({:.3}% of 1 core)", audio_secs, elapsed.as_secs_f64() * 1000.0, cpu_pct);
    println!(
        "Volume: {:.0}% | Input: {:.1} LUFS | Output: {:.1} LUFS | Short-Term: {:.1} LUFS | TruePeak: {:.2} dBTP | AGC: {:+.1} dB | Limiter GR: {:.1} dB",
        meters.volume_percent,
        meters.input_momentary_lufs,
        meters.output_momentary_lufs,
        meters.output_short_term_lufs,
        meters.output_true_peak_dbtp,
        meters.agc_gain_db,
        meters.limiter_gr_db
    );
    Ok(())
}

fn run_bench(volume: f32, preset: Preset) {
    let sr = 48_000;
    let duration_secs = 10;
    let frames = sr * duration_secs;
    let mut stereo = Vec::with_capacity(frames * 2);

    // 10-second synthetic dynamic program:
    // 0-3s: very quiet dialogue-like midband (-32 dBFS)
    // 3-6s: normal music (-16 dBFS)
    // 6-8s: loud transient peak (-1 dBFS)
    // 8-10s: near silence (-68 dBFS noise floor check)
    for i in 0..frames {
        let t = i as f32 / sr as f32;
        let env = if t < 3.0 {
            db_to_linear(-32.0)
        } else if t < 6.0 {
            db_to_linear(-16.0)
        } else if t < 8.0 {
            db_to_linear(-1.5)
        } else {
            db_to_linear(-68.0)
        };
        let sig = env * (0.65 * (2.0 * PI * 320.0 * t).sin() + 0.35 * (2.0 * PI * 1800.0 * t).sin());
        stereo.push(sig);
        stereo.push(sig);
    }

    let mut engine = BoosterEngine::new(sr as f64, 2);
    engine.apply_params(BoosterParams {
        volume_percent: volume,
        preset,
        bypass: false,
        ceiling_dbtp: -0.5,
        ..Default::default()
    });

    let start = Instant::now();
    // Simulate real-time 480-frame (10 ms) WASAPI blocks
    let mut max_peak = 0.0_f32;
    let mut quiet_out_rms_acc = 0.0_f64;
    let mut silence_out_rms_acc = 0.0_f64;
    for (block_idx, chunk) in stereo.as_chunks_mut::<960>().0.iter_mut().enumerate() {
        engine.process(chunk);
        for &s in chunk.iter() {
            max_peak = max_peak.max(s.abs());
        }
        let t = block_idx as f32 * 0.01;
        if (1.5..2.9).contains(&t) {
            for &s in chunk.iter() {
                quiet_out_rms_acc += (s as f64) * (s as f64);
            }
        } else if (8.5..9.9).contains(&t) {
            for &s in chunk.iter() {
                silence_out_rms_acc += (s as f64) * (s as f64);
            }
        }
    }
    let elapsed = start.elapsed();

    let quiet_rms_db = 10.0 * (quiet_out_rms_acc / (140.0 * 960.0)).max(1e-12).log10();
    let silence_rms_db = 10.0 * (silence_out_rms_acc / (140.0 * 960.0)).max(1e-12).log10();
    let peak_db = 20.0 * (max_peak as f64).max(1e-12).log10();

    println!("=== Yelloud 10s Benchmark (10 ms blocks @ 48 kHz) ===");
    println!(
        "Processing time: {:.2} ms for 10,000 ms audio ({:.3}% single-core CPU)",
        elapsed.as_secs_f64() * 1000.0,
        (elapsed.as_secs_f64() / 10.0) * 100.0
    );
    println!("Quiet (-32 dBFS input) -> Output RMS: {:.1} dBFS", quiet_rms_db);
    println!("Silence (-68 dBFS input) -> Output RMS: {:.1} dBFS (noise gate check)", silence_rms_db);
    println!("Absolute Max Sample Peak across 10s: {:.2} dBFS (ceiling: -0.50 dBTP)", peak_db);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_wav_specs_are_rejected() {
        let valid = WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        assert!(validate_wav_spec(valid).is_ok());
        assert!(validate_wav_spec(WavSpec { sample_rate: 0, ..valid }).is_err());
        assert!(validate_wav_spec(WavSpec { sample_rate: u32::MAX, ..valid }).is_err());
        assert!(validate_wav_spec(WavSpec { bits_per_sample: 0, ..valid }).is_err());
        assert!(validate_wav_spec(WavSpec { bits_per_sample: 64, ..valid }).is_err());
        assert!(validate_wav_spec(WavSpec { channels: 8, ..valid }).is_err());
    }
}
