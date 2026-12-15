use dsp_engine::MasterEngine;
use protocol::{AudioCommand, ParamId};
fn main() {
    for (name, wave, note) in [
        ("sine", 0.0f32, 48u8),
        ("saw", 1.0, 48),
        ("square", 2.0, 48),
        ("saw_low", 1.0, 36),
    ] {
        let mut e = MasterEngine::new(48000.0);
        for (p, v) in [
            (ParamId::Osc1Wave, wave),
            (ParamId::Osc2Wave, wave),
            (ParamId::Osc1Level, 0.8),
            (ParamId::Osc2Level, 0.45),
            (ParamId::Osc2DetuneCents, 7.0),
            (ParamId::SubLevel, 0.25),
            (ParamId::NoiseLevel, 0.05),
            (ParamId::FilterCutoff, 0.72),
            (ParamId::FilterResonance, 0.35),
            (ParamId::FilterDrive, 0.15),
            (ParamId::FilterMix, 1.0),
            (ParamId::AmpAttack, 0.01),
            (ParamId::AmpDecay, 0.25),
            (ParamId::AmpSustain, 0.65),
            (ParamId::AmpRelease, 0.35),
            (ParamId::ModEnvAmount, 0.45),
            (ParamId::ModAttack, 0.02),
            (ParamId::ModDecay, 0.3),
            (ParamId::Lfo1Rate, 2.0),
            (ParamId::Lfo1Amount, 0.1),
            (ParamId::ChorusMix, 0.12),
            (ParamId::DelayMix, 0.18),
            (ParamId::ReverbMix, 0.22),
            (ParamId::SynthLevel, 0.8),
            (ParamId::MasterGain, 0.8),
            (ParamId::Tempo, 122.0),
        ] {
            e.handle_command(&AudioCommand::SetParam { param: p, value: v });
        }
        e.handle_command(&AudioCommand::NoteOn {
            channel: 0,
            note,
            velocity: 100,
        });
        let mut buf = vec![0f32; 512 * 2];
        let mut out = Vec::new();
        for i in 0..94 {
            e.process_block(&mut buf);
            if i >= 20 {
                for fr in buf.chunks(2) {
                    out.push(fr[0]);
                }
            }
        }
        let mut f = std::fs::File::create(format!("/tmp/opencode/tone_{name}.raw")).unwrap();
        use std::io::Write;
        for s in &out {
            f.write_all(&s.to_le_bytes()).unwrap();
        }
    }
    println!("done");
}
