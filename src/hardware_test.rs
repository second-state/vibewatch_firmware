use crate::{
    audio,
    touch::{SwipeDirection, TouchGesture, TouchInput},
    ui::UI,
    watch_ui::hardware_test_back,
};

const CAPACITY: usize = audio::SAMPLE_RATE as usize * 5;
const BLOCK: usize = audio::SAMPLE_RATE as usize / 50;

enum Mode {
    Idle,
    Recording,
    Full,
    Playing(usize),
}

fn play_block(samples: &[i16]) -> anyhow::Result<()> {
    let mut buffer = [0u8; BLOCK * 2];
    let bytes = &mut buffer[..samples.len() * 2];
    for (pair, sample) in bytes.chunks_exact_mut(2).zip(samples) {
        pair.copy_from_slice(&sample.to_le_bytes());
    }
    anyhow::ensure!(
        audio::write_speaker_bytes(bytes)? == bytes.len(),
        "short speaker write"
    );
    Ok(())
}

pub async fn run(gui: &mut UI, touch: &mut TouchInput) -> anyhow::Result<()> {
    let mut samples = Vec::<i16>::new();
    if samples.try_reserve_exact(CAPACITY).is_err() {
        gui.show_hardware_test("Not enough memory", &[]).await?;
        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        return Ok(());
    }
    samples.resize(CAPACITY, 0);
    let mut count = 0;
    let mut mode = Mode::Idle;
    gui.show_hardware_test("Mic + Speaker", &[]).await?;
    loop {
        tokio::select! {
            biased;
            gesture = touch.next_gesture() => match gesture {
                None | Some(TouchGesture::Swipe { direction: SwipeDirection::Right, .. }) => return Ok(()),
                Some(TouchGesture::Click { start, end }) if hardware_test_back(start) && hardware_test_back(end) => return Ok(()),
                Some(TouchGesture::Press { point }) if !hardware_test_back(point) => {
                    count = 0;
                    mode = Mode::Recording;
                    gui.show_hardware_test("Recording...", &[]).await?;
                }
                Some(TouchGesture::Click { .. } | TouchGesture::SwipeCancel { .. } | TouchGesture::Swipe { .. })
                    if matches!(mode, Mode::Recording | Mode::Full) => {
                    if count == 0 {
                        mode = Mode::Idle;
                        gui.show_hardware_test("Hold longer", &[]).await?;
                    } else {
                        mode = Mode::Playing(0);
                        gui.show_hardware_test("Playing...", &samples[..count]).await?;
                    }
                }
                _ => {}
            },
            _ = tokio::task::yield_now(), if matches!(mode, Mode::Recording | Mode::Playing(_)) => {
                match mode {
                    Mode::Recording => {
                        let end = (count + BLOCK).min(CAPACITY);
                        match audio::read_mic_i16(&mut samples[count..end]) {
                            Ok(read) if read == end - count => {
                                count = end;
                                if count == CAPACITY {
                                    mode = Mode::Full;
                                    gui.show_hardware_test("Full - release", &[]).await?;
                                }
                            }
                            result => {
                                log::warn!("Hardware test mic read: {result:?}");
                                mode = Mode::Idle;
                                gui.show_hardware_test("Mic read failed", &[]).await?;
                            }
                        }
                    }
                    Mode::Playing(offset) => {
                        let end = (offset + BLOCK).min(count);
                        if let Err(error) = play_block(&samples[offset..end]) {
                            log::warn!("Hardware test playback: {error:?}");
                            mode = Mode::Idle;
                            gui.show_hardware_test("Speaker failed", &samples[..count]).await?;
                        } else if end == count {
                            mode = Mode::Idle;
                            gui.show_hardware_test("Playback done", &samples[..count]).await?;
                        } else {
                            mode = Mode::Playing(end);
                        }
                    }
                    Mode::Idle | Mode::Full => unreachable!(),
                }
            }
        }
    }
}
