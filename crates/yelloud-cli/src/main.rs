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

fn run_process(
    input: PathBuf,
    output: PathBuf,
    volume: f32,
    preset: Preset,
    ceiling: f32,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut reader = WavReader::open(&input)?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    if channels != 1 && channels != 2 {
        return Err("Only mono (1ch) and stereo (2ch) WAV files are supported".into());
    }

    let raw_samples: Vec<f32> = match spec.sample_format {
        SampleFormat::Float => reader.samples::<f32>().collect::<Result<Vec<_>, _>>()?,
        SampleFormat::Int => {
            let max_val = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| (v as f32) / max_val))
                .collect::<Result<Vec<_>, _>>()?
        }
    };

    let mut stereo: Vec<f32> = if channels == 1 {
        raw_samples.iter().flat_map(|&s| [s, s]).collect()
    } else {
        raw_samples
    };

    let mut engine = BoosterEngine::new(spec.sample_rate as f64, 2);
    engine.apply_params(BoosterParams {
        volume_percent: volume,
        preset,
        bypass: false,
        ceiling_dbtp: ceiling,
        ..Default::default()
    });

    let start = Instant::now();
    engine.process(&mut stereo);
    let elapsed = start.elapsed();

    let meters = engine.meters();
    let audio_secs = (stereo.len() / 2) as f64 / spec.sample_rate as f64;
    let cpu_pct = (elapsed.as_secs_f64() / audio_secs) * 100.0;

    let out_spec = WavSpec {
        channels: 2,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut writer = WavWriter::create(&output, out_spec)?;
    for &s in &stereo {
        writer.write_sample(s)?;
    }
    writer.finalize()?;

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
