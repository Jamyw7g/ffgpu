//! Search the two semantically equivalent texture paths on this device.
//! Trials share uploaded textures and the render target. Only the winning label is cached.
use super::{Picture, RenderSession, RgbaImage, max_error};
use crate::{Gpu, Options, Timing, Trial, Tune, gpu::Timer, tune::store};
use anyhow::{Result, ensure};
use std::fs;

const GENERIC: &str = "generic";
const SIZED: &str = "sized";

pub(super) fn choose(
    gpu: &Gpu,
    picture: &Picture,
    images: &[RgbaImage],
    opt: &Options,
    build: impl Fn(&str, &str) -> Result<RenderSession>,
) -> Result<RenderSession> {
    ensure!(
        (1..=101).contains(&opt.samples),
        "Sample count must be between 1 and 101"
    );
    let generic = picture.fragment_wgsl();
    let sizes: Vec<_> = images.iter().map(RgbaImage::dimensions).collect();
    let sized = (!sizes.is_empty()).then(|| picture.fragment(Some(&sizes)));
    let mut reference = if opt.verify {
        Some(picture.render_cpu(images)?)
    } else {
        None
    };
    let mut prepare = |name: &str, compare: bool| -> Result<(RenderSession, u8)> {
        let source = match name {
            GENERIC => &generic,
            SIZED if sized.is_some() => sized.as_ref().unwrap(),
            _ => anyhow::bail!("Unknown rendering variant {name}"),
        };
        let mut session = build(name, source)?;
        let mut error = 0;
        if compare || opt.verify {
            let frame = session.run()?;
            if let Some(expected) = &reference {
                error = max_error(&frame, expected)?;
                ensure!(
                    error <= 2,
                    "Rendering variant {name} has a max channel error of {error}/255, exceeding the 2/255 tolerance"
                );
                if opt.verify {
                    session.verified_error = Some(error);
                }
            } else {
                reference = Some(frame);
            }
        }
        Ok((session, error))
    };
    if sized.is_none() || opt.tune == Tune::Baseline {
        let mut session = prepare(GENERIC, false)?.0;
        if opt.tune == Tune::Baseline {
            session.report.source = "baseline";
        }
        return Ok(session);
    }

    let cache = opt.cache.as_ref().map(|dir| {
        let mut key = blake3::Hasher::new();
        key.update(b"ffgpu-render-v1");
        key.update(gpu.fingerprint.as_bytes());
        key.update(picture.vertex_wgsl().as_bytes());
        key.update(generic.as_bytes());
        key.update(sized.as_ref().unwrap().as_bytes());
        for img in images {
            key.update(&img.width().to_le_bytes());
            key.update(&img.height().to_le_bytes());
        }
        dir.join(format!("render-{}.json", key.finalize().to_hex()))
    });
    if opt.tune == Tune::Auto
        && let Some(path) = &cache
        && let Ok(bytes) = fs::read(path)
        && let Ok(label) = serde_json::from_slice::<String>(&bytes)
        && let Ok((mut session, _)) = prepare(&label, false)
    {
        session.report.source = "cache";
        return Ok(session);
    }
    let [w, h] = picture.size;
    // Avoid two extra full-frame readbacks on very small or memory-heavy images.
    if opt.tune == Tune::Off
        || (opt.tune == Tune::Auto && !(65_536..=16_777_216).contains(&(w * h)))
    {
        return prepare(SIZED, false)
            .or_else(|_| prepare(GENERIC, false))
            .map(|(s, _)| s);
    }

    let mut accepted = vec![];
    let mut rejected = vec![];
    for label in [GENERIC, SIZED] {
        match prepare(label, true) {
            Ok((session, delta)) => {
                accepted.push((session, delta, Vec::with_capacity(opt.samples)))
            }
            Err(e) => rejected.push(format!("{label} {e:#}")),
        }
    }
    ensure!(
        !accepted.is_empty(),
        "No usable rendering variant, {rejected:?}"
    );
    let timer = Timer::new(gpu);
    let n = accepted.len();
    for round in 0..opt.samples + 3 {
        for j in 0..n {
            let (s, _, times) = &mut accepted[(round + j) % n];
            let us = timer.measure(&s.report.selected, 1, |encoder, q| {
                s.encode_timed(encoder, q)
            })?;
            if round >= 3 {
                times.push(us);
            }
        }
    }
    let mut best = None;
    let mut fastest = f64::INFINITY;
    let mut trials = vec![];
    for (session, delta, times) in accepted {
        let timing = Timing::summarize(times, 1)?;
        let median = timing.median_us;
        trials.push(Trial {
            name: session.report.selected.clone(),
            timing,
            max_abs_error: f32::from(delta) / 255.,
        });
        if median < fastest {
            fastest = median;
            best = Some(session);
        }
    }
    let mut selected = best.unwrap();
    let report = &mut selected.report;
    report.trials = trials;
    report.rejected = rejected;
    report.source = if opt.verify {
        "measured_cpu_checked"
    } else {
        "measured_gpu_checked"
    };
    if let Some(path) = cache
        && let Err(e) = store(&path, &serde_json::to_string(&report.selected)?)
    {
        eprintln!("Could not write rendering cache {}. {e}", path.display());
    }
    Ok(selected)
}
