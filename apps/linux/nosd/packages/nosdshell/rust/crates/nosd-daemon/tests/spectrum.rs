mod common;

use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nosd_daemon::hub::Hub;
use nosd_daemon::spectrum::dsp::{
    bar_frequency_range, encode_bars_f32le, monstercat_smooth, SilenceState, SpectrumAnalyzer,
    BAR_DECAY, DEFAULT_BAR_COUNT, FFT_SIZE, MAX_FREQ_HZ, MIN_FREQ_HZ, SAMPLE_RATE,
};
use nosd_daemon::spectrum::pulse::{self, PulseError, PulseRecordStream};
use nosd_daemon::spectrum::{SpectrumConfig, SpectrumController, TOPIC};
use nosd_protocol::{
    decode_message, Call, Hello, Message, Reply, Snapshot, Topics, Value, PROTOCOL_VERSION,
};

use common::{recv_sink_message, wait_until, TempDir};

// ---------------------------------------------------------------------------
// DSP 测试
// ---------------------------------------------------------------------------

fn sine_wave_phase(
    frequency: f32,
    amplitude: f32,
    sample_rate: u32,
    start_index: usize,
    len: usize,
) -> Vec<f32> {
    (0..len)
        .map(|offset| {
            let n = start_index + offset;
            let phase = 2.0 * std::f32::consts::PI * frequency * n as f32 / sample_rate as f32;
            phase.sin() * amplitude
        })
        .collect()
}

fn sine_wave(frequency: f32, amplitude: f32, sample_rate: u32, len: usize) -> Vec<f32> {
    sine_wave_phase(frequency, amplitude, sample_rate, 0, len)
}

fn peak_index(bars: &[f32]) -> usize {
    let mut best = 0usize;
    for (index, &value) in bars.iter().enumerate() {
        if value > bars[best] {
            best = index;
        }
    }
    best
}

fn peak_value(bars: &[f32]) -> f32 {
    bars.iter().copied().fold(0.0f32, f32::max)
}

#[test]
fn fft_pure_tones_hit_expected_log_bars() {
    let bar_count = DEFAULT_BAR_COUNT;
    // 独立计算对数分箱位置。
    let expected_bar = |frequency: f32| -> usize {
        let ratio = (MAX_FREQ_HZ / MIN_FREQ_HZ).ln() as f64;
        let position =
            bar_count as f64 * ((frequency / MIN_FREQ_HZ).ln() as f64) / ratio;
        position.floor() as usize
    };

    for fft_size in [FFT_SIZE, 1024] {
        for frequency in [440.0f32, 4000.0f32] {
            let mut analyzer =
                SpectrumAnalyzer::with_fft_size(bar_count, SAMPLE_RATE, fft_size);
            analyzer.feed(&sine_wave(frequency, 0.5, SAMPLE_RATE, fft_size));
            let frame = analyzer.analyze();
            assert_eq!(frame.silence, SilenceState::Active);
            assert_eq!(frame.bars.len(), bar_count);

            let expected = expected_bar(frequency);
            let (range_low, range_high) = bar_frequency_range(bar_count, expected);
            assert!(
                range_low <= frequency && frequency < range_high,
                "expected bar {expected} range [{range_low}, {range_high}) does not contain {frequency}"
            );
            let peak = peak_index(&frame.bars);
            // 2048 点在两种测试频率都精确命中对数分箱；1024 点频率分辨率为 43 Hz，
            // 440 Hz 距柱边界 434 Hz 仅 6 Hz，允许落在相邻的下一柱（峰值能量跨边界）。
            if fft_size == 1024 && (frequency - 440.0).abs() < 1.0 {
                assert!(
                    peak == expected || peak + 1 == expected,
                    "fft={fft_size} freq={frequency} peak bar {peak}, expected {expected} or {}",
                    expected - 1
                );
            } else {
                assert_eq!(
                    peak, expected,
                    "fft={fft_size} freq={frequency} peak bar {peak}, expected {expected}, bars={:?}",
                    frame.bars
                );
            }
            let max_value = frame.bars[peak];
            assert!(max_value > 0.5, "weak peak {max_value}");
            for (index, &value) in frame.bars.iter().enumerate() {
                assert!(value.is_finite(), "non-finite bar at {index}");
                assert!((0.0..=1.0).contains(&value), "bar {index} out of range: {value}");
                if index != peak {
                    assert!(
                        value < max_value - 1e-4,
                        "non-peak bar {index} is not below peak {max_value}: {value}"
                    );
                }
            }
        }
    }
}

#[test]
fn dc_and_zero_inputs_produce_zero_bars() {
    let mut analyzer = SpectrumAnalyzer::new(DEFAULT_BAR_COUNT, SAMPLE_RATE);
    analyzer.feed(&vec![0.5f32; FFT_SIZE]);
    let frame = analyzer.analyze();
    assert_eq!(frame.silence, SilenceState::Active);
    assert!(
        frame.bars.iter().all(|&value| value == 0.0),
        "DC input must produce zero bars: {:?}",
        frame.bars
    );

    let mut analyzer = SpectrumAnalyzer::new(DEFAULT_BAR_COUNT, SAMPLE_RATE);
    analyzer.feed(&vec![0.0f32; FFT_SIZE]);
    let frame = analyzer.analyze();
    // 46 ms 全零尚未满足 500 ms 静音阈值，但输出仍必须全零。
    assert_eq!(frame.silence, SilenceState::Active);
    assert!(frame.bars.iter().all(|&value| value == 0.0));
}

#[test]
fn monstercat_smoothing_spreads_peak_symmetrically() {
    let raw = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
    let out = monstercat_smooth(&raw);
    assert_eq!(out[3], 1.0);
    assert!((out[2] - 0.5).abs() < 1e-6);
    assert!((out[4] - 0.5).abs() < 1e-6);
    assert!((out[1] - 0.25).abs() < 1e-6);
    assert!((out[5] - 0.25).abs() < 1e-6);
    assert!(out[0] < out[1]);
    assert!(out[6] < out[5]);

    let edge = monstercat_smooth(&[1.0f32, 0.0]);
    assert_eq!(edge[0], 1.0);
    assert!((edge[1] - 0.5).abs() < 1e-6);
}

#[test]
fn agc_normalizes_loud_and_quiet_tones_to_unit_range() {
    for amplitude in [0.02f32, 0.5] {
        let mut analyzer = SpectrumAnalyzer::new(DEFAULT_BAR_COUNT, SAMPLE_RATE);
        let mut frame = analyzer.analyze();
        for block in 0..3usize {
            let samples = sine_wave_phase(
                440.0,
                amplitude,
                SAMPLE_RATE,
                block * FFT_SIZE,
                FFT_SIZE,
            );
            analyzer.feed(&samples);
            frame = analyzer.analyze();
            for &value in &frame.bars {
                assert!(
                    (0.0..=1.0).contains(&value),
                    "AGC out of range for amplitude {amplitude}: {value}"
                );
            }
        }
        assert_eq!(frame.silence, SilenceState::Active);
        let peak = peak_value(&frame.bars);
        assert!(
            peak > 0.9 && peak <= 1.0,
            "AGC peak {peak} for amplitude {amplitude}"
        );
    }
}

#[test]
fn bars_decay_exponentially_before_silence() {
    let mut analyzer = SpectrumAnalyzer::new(DEFAULT_BAR_COUNT, SAMPLE_RATE);
    analyzer.feed(&sine_wave(440.0, 0.5, SAMPLE_RATE, FFT_SIZE));
    let first = analyzer.analyze();
    let first_peak = peak_value(&first.bars);
    assert!(first_peak > 0.9);

    // 一个完整窗口的零（46 ms）让 FFT 归零，但未达到 500 ms 静音阈值。
    analyzer.feed(&vec![0.0f32; FFT_SIZE]);
    assert!(!analyzer.is_silent());
    let second = analyzer.analyze();
    assert_eq!(second.silence, SilenceState::Active);
    for index in 0..DEFAULT_BAR_COUNT {
        let previous = first.bars[index];
        let current = second.bars[index];
        assert!(current <= previous + 1e-6);
        if previous > 1e-4 {
            let expected = previous * BAR_DECAY;
            assert!(
                (current - expected).abs() < 1e-4,
                "bar {index}: previous={previous}, current={current}, expected={expected}"
            );
        }
    }
    assert!(peak_value(&second.bars) < first_peak);
}

#[test]
fn silence_after_500ms_outputs_zero_frame_and_recovers() {
    let mut analyzer = SpectrumAnalyzer::new(DEFAULT_BAR_COUNT, SAMPLE_RATE);
    analyzer.feed(&sine_wave(440.0, 0.5, SAMPLE_RATE, FFT_SIZE));
    let frame = analyzer.analyze();
    assert_eq!(frame.silence, SilenceState::Active);

    // 500 ms @ 44.1 kHz = 22050 样本。
    let threshold = (SAMPLE_RATE as usize) * 500 / 1000;
    let chunk = vec![0.0f32; 512];
    let mut fed = 0usize;
    while fed + chunk.len() < threshold {
        analyzer.feed(&chunk);
        fed += chunk.len();
        assert!(!analyzer.is_silent(), "silent before 500ms at {fed} samples");
    }
    let remainder = threshold - 1 - fed;
    if remainder > 0 {
        analyzer.feed(&vec![0.0f32; remainder]);
    }
    assert!(!analyzer.is_silent());
    let still_active = analyzer.analyze();
    assert_eq!(still_active.silence, SilenceState::Active);

    // 最后一个样本达到 500 ms。
    analyzer.feed(&[0.0f32]);
    assert!(analyzer.is_silent());
    let silent = analyzer.analyze();
    assert_eq!(silent.silence, SilenceState::Silent);
    assert!(silent.bars.iter().all(|&value| value == 0.0));

    // 低于阈值的噪声仍保持静音态。
    analyzer.feed(&vec![1.0e-4f32; 512]);
    assert!(analyzer.is_silent());
    assert_eq!(analyzer.analyze().silence, SilenceState::Silent);

    // 有声输入立即恢复。
    analyzer.feed(&sine_wave(880.0, 0.5, SAMPLE_RATE, FFT_SIZE));
    assert!(!analyzer.is_silent());
    let recovered = analyzer.analyze();
    assert_eq!(recovered.silence, SilenceState::Active);
    assert!(peak_value(&recovered.bars) > 0.5);
}

#[test]
fn f32le_packing_matches_nosd_spectrum_set_bytes() {
    let bars = vec![0.0f32, 0.25, 0.5, 1.0, 0.125, 0.9995];
    let bytes = encode_bars_f32le(&bars);
    assert_eq!(bytes.len(), bars.len() * 4);
    // bridge/src/ring_series.cpp 的 NosdSpectrum::setBytes：
    // bits = p[0] | p[1]<<8 | p[2]<<16 | p[3]<<24; std::bit_cast<float>(bits)
    let decoded: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|chunk| {
            let bits = u32::from(chunk[0])
                | (u32::from(chunk[1]) << 8)
                | (u32::from(chunk[2]) << 16)
                | (u32::from(chunk[3]) << 24);
            f32::from_bits(bits)
        })
        .collect();
    assert_eq!(decoded, bars);
    // 1.0f32 = 0x3f800000 -> little-endian [00, 00, 80, 3f]
    assert_eq!(&bytes[12..16], &[0x00, 0x00, 0x80, 0x3f]);
}

// ---------------------------------------------------------------------------
// 测试用 Pulse native 协议 mock 服务器
// ---------------------------------------------------------------------------

const MOCK_STREAM_CHANNEL: u32 = 3;
const MOCK_PACKET_SAMPLES: usize = 882;

struct MockPulseServer {
    _dir: TempDir,
    path: PathBuf,
    events: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl MockPulseServer {
    fn start(tone_freq: f32, amplitude: f32) -> Self {
        let dir = TempDir::new("spectrum-mock");
        let path = dir.path().join("native");
        let listener = UnixListener::bind(&path).expect("bind mock pulse socket");
        listener
            .set_nonblocking(true)
            .expect("set listener nonblocking");
        let events = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let join = {
            let events = events.clone();
            let stop = stop.clone();
            thread::Builder::new()
                .name("mock-pulse-server".to_owned())
                .spawn(move || {
                    loop {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        match listener.accept() {
                            Ok((stream, _)) => {
                                stream.set_nonblocking(false).expect("set blocking");
                                stream
                                    .set_read_timeout(Some(Duration::from_millis(100)))
                                    .expect("set read timeout");
                                record(&events, "accept");
                                handle_mock_connection(
                                    stream, &events, &stop, tone_freq, amplitude,
                                );
                            }
                            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(5));
                            }
                            Err(_) => break,
                        }
                    }
                })
                .expect("spawn mock pulse server")
        };
        Self {
            _dir: dir,
            path,
            events,
            stop,
            join: Some(join),
        }
    }

    fn event_count(&self, name: &str) -> usize {
        self.events
            .lock()
            .expect("events lock")
            .iter()
            .filter(|event| event.as_str() == name)
            .count()
    }

    fn wait_event(&self, name: &str, count: usize, timeout: Duration) -> bool {
        wait_until(|| self.event_count(name) >= count, timeout)
    }
}

impl Drop for MockPulseServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn record(events: &Arc<Mutex<Vec<String>>>, name: &str) {
    events.lock().expect("events lock").push(name.to_owned());
}

fn is_timeout_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn mock_u32(value: u32) -> Vec<u8> {
    let mut out = vec![b'L'];
    out.extend_from_slice(&value.to_be_bytes());
    out
}

fn mock_string(value: &str) -> Vec<u8> {
    let mut out = vec![b't'];
    out.extend_from_slice(value.as_bytes());
    out.push(0);
    out
}

fn mock_usec(value: u64) -> Vec<u8> {
    let mut out = vec![b'U'];
    out.extend_from_slice(&value.to_be_bytes());
    out
}

fn mock_read_packet(stream: &mut UnixStream) -> io::Result<Option<(u32, Vec<u8>)>> {
    let mut first = [0u8; 1];
    match stream.read(&mut first) {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::Interrupted => return Err(err),
        Err(err) => return Err(err),
    }
    let mut header = [0u8; 20];
    header[0] = first[0];
    stream.read_exact(&mut header[1..])?;
    let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let channel = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
    let mut payload = vec![0u8; length];
    stream.read_exact(&mut payload)?;
    Ok(Some((channel, payload)))
}

fn send_mock_packet(stream: &mut UnixStream, channel: u32, payload: &[u8]) -> io::Result<()> {
    let mut header = [0u8; 20];
    header[0..4].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    header[4..8].copy_from_slice(&channel.to_be_bytes());
    stream.write_all(&header)?;
    stream.write_all(payload)?;
    Ok(())
}

fn send_mock_reply(stream: &mut UnixStream, tag: u32, args: &[u8]) -> io::Result<()> {
    let mut payload = mock_u32(2);
    payload.extend(mock_u32(tag));
    payload.extend_from_slice(args);
    send_mock_packet(stream, u32::MAX, &payload)
}

struct MockTagReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> MockTagReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn raw_u8(&mut self) -> u8 {
        assert!(self.pos < self.data.len(), "tagstruct overflow");
        let byte = self.data[self.pos];
        self.pos += 1;
        byte
    }

    fn raw_u32(&mut self) -> u32 {
        assert!(self.pos + 4 <= self.data.len(), "tagstruct overflow u32");
        let bytes = &self.data[self.pos..self.pos + 4];
        self.pos += 4;
        u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
    }

    fn expect_tag(&mut self, expected: u8) {
        let tag = self.raw_u8();
        assert_eq!(tag, expected, "unexpected tag {}", tag as char);
    }

    fn u8(&mut self) -> u8 {
        self.expect_tag(b'B');
        self.raw_u8()
    }

    fn u32(&mut self) -> u32 {
        self.expect_tag(b'L');
        self.raw_u32()
    }

    fn boolean(&mut self) -> bool {
        match self.raw_u8() {
            b'1' => true,
            b'0' => false,
            other => panic!("unexpected boolean tag {}", other as char),
        }
    }

    fn string(&mut self) -> String {
        self.expect_tag(b't');
        let start = self.pos;
        while self.pos < self.data.len() && self.data[self.pos] != 0 {
            self.pos += 1;
        }
        assert!(self.pos < self.data.len(), "unterminated string");
        let bytes = &self.data[start..self.pos];
        self.pos += 1; // NUL
        String::from_utf8(bytes.to_vec()).expect("utf8 string")
    }

    fn arbitrary(&mut self) -> (Vec<u8>, usize) {
        self.expect_tag(b'x');
        let len = self.raw_u32() as usize;
        assert!(self.pos + len <= self.data.len(), "arbitrary overflow");
        let bytes = self.data[self.pos..self.pos + len].to_vec();
        self.pos += len;
        (bytes, len)
    }

    fn sample_spec(&mut self) -> (u8, u8, u32) {
        self.expect_tag(b'a');
        let format = self.raw_u8();
        let channels = self.raw_u8();
        let rate = self.raw_u32();
        (format, channels, rate)
    }

    fn channel_map(&mut self) -> Vec<u8> {
        self.expect_tag(b'm');
        let channels = self.raw_u8() as usize;
        (0..channels).map(|_| self.raw_u8()).collect()
    }

    fn cvolume(&mut self) -> Vec<u32> {
        self.expect_tag(b'v');
        let channels = self.raw_u8() as usize;
        (0..channels).map(|_| self.raw_u32()).collect()
    }

    fn proplist(&mut self) -> Vec<(String, String)> {
        self.expect_tag(b'P');
        let mut entries = Vec::new();
        loop {
            assert!(self.pos < self.data.len(), "unterminated proplist");
            if self.data[self.pos] == b'N' {
                self.pos += 1;
                break;
            }
            let key = self.string();
            let declared = self.u32() as usize;
            let (mut bytes, consumed) = self.arbitrary();
            assert_eq!(declared, consumed, "proplist value length mismatch");
            assert_eq!(bytes.pop(), Some(0), "proplist value missing NUL");
            let value = String::from_utf8(bytes).expect("proplist utf8");
            entries.push((key, value));
        }
        entries
    }

    fn is_empty(&self) -> bool {
        self.pos == self.data.len()
    }
}

fn handle_mock_connection(
    mut stream: UnixStream,
    events: &Arc<Mutex<Vec<String>>>,
    stop: &Arc<AtomicBool>,
    tone_freq: f32,
    amplitude: f32,
) {
    let mut phase_index = 0usize;
    loop {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let packet = match mock_read_packet(&mut stream) {
            Ok(Some(packet)) => packet,
            Ok(None) => return,
            Err(err) if is_timeout_error(&err) => continue,
            Err(_) => return,
        };
        let (channel, payload) = packet;
        if channel != u32::MAX {
            continue;
        }
        assert!(payload.len() >= 10, "short command packet");
        let mut head = MockTagReader::new(&payload);
        let command = head.u32();
        let tag = head.u32();
        let args = &payload[10..];
        match command {
            8 => {
                // AUTH
                let mut reader = MockTagReader::new(args);
                let version = reader.u32();
                assert!(version >= 8, "bad protocol version {version}");
                let (cookie, len) = reader.arbitrary();
                assert_eq!(len, 256, "cookie length");
                let _ = cookie;
                assert!(reader.is_empty());
                record(events, "auth");
                send_mock_reply(&mut stream, tag, &mock_u32(35)).expect("send auth reply");
            }
            9 => {
                // SET_CLIENT_NAME
                let mut reader = MockTagReader::new(args);
                let props = reader.proplist();
                assert!(
                    props
                        .iter()
                        .any(|(k, v)| k == "application.name" && v == "nosd-daemon"),
                    "missing application.name: {props:?}"
                );
                assert!(reader.is_empty());
                record(events, "set_client_name");
                send_mock_reply(&mut stream, tag, &mock_u32(7)).expect("send name reply");
            }
            5 => {
                // CREATE_RECORD_STREAM
                let mut reader = MockTagReader::new(args);
                let (format, channels, rate) = reader.sample_spec();
                assert_eq!(format, 5, "expected FLOAT32LE");
                assert_eq!(channels, 1);
                assert_eq!(rate, 44_100);
                assert_eq!(reader.channel_map(), vec![0]);
                assert_eq!(reader.u32(), u32::MAX);
                assert_eq!(reader.string(), "@DEFAULT_MONITOR@");
                assert_eq!(reader.u32(), u32::MAX);
                assert!(!reader.boolean(), "corked must be false");
                assert_eq!(reader.u32(), 3_528, "fragsize");
                for _ in 0..7 {
                    assert!(!reader.boolean(), "v12 stream flag must be false");
                }
                assert!(!reader.boolean(), "peak_detect");
                assert!(reader.boolean(), "adjust_latency");
                let props = reader.proplist();
                assert!(
                    props
                        .iter()
                        .any(|(k, v)| k == "application.name" && v == "nosd-daemon"),
                    "missing app name in create proplist: {props:?}"
                );
                assert_eq!(reader.u32(), u32::MAX, "direct_on_input_idx");
                assert!(!reader.boolean(), "early_requests");
                // 必须为 false：PipeWire-Pulse 对被动录音流会延迟 CREATE 回复到 link 建立后；
                // 空载 sink 不建链会导致握手超时（省电由双重门控与静音释放流负责）。
                assert!(!reader.boolean(), "dont_inhibit_auto_suspend");
                assert!(!reader.boolean(), "fail_on_suspend");
                assert_eq!(reader.u8(), 0, "n_formats");
                assert_eq!(reader.cvolume(), vec![0x0001_0000]);
                for _ in 0..5 {
                    assert!(!reader.boolean(), "v22 bool");
                }
                assert!(reader.is_empty(), "unexpected trailing create parameters");
                record(events, "create");

                // 回复：channel / index / maxlength / fragsize / sample_spec / channel_map /
                // source_index / source_name / suspended / usec latency / format_info
                let mut reply = Vec::new();
                reply.extend(mock_u32(MOCK_STREAM_CHANNEL));
                reply.extend(mock_u32(42));
                reply.extend(mock_u32(65_536));
                reply.extend(mock_u32(3_528));
                reply.push(b'a');
                reply.push(5);
                reply.push(1);
                reply.extend_from_slice(&44_100u32.to_be_bytes());
                reply.push(b'm');
                reply.push(1);
                reply.push(0);
                reply.extend(mock_u32(0));
                reply.extend(mock_string("mock.monitor"));
                reply.push(b'0'); // suspended = false
                reply.extend(mock_usec(0));
                reply.push(b'f');
                reply.push(b'B');
                reply.push(1); // PCM encoding
                reply.push(b'P');
                reply.push(b'N');
                send_mock_reply(&mut stream, tag, &reply).expect("send create reply");

                // 在 PCM 数据前插入一条控制 channel 事件（非 ERROR），客户端必须忽略。
                let mut control = mock_u32(3);
                control.extend(mock_u32(u32::MAX));
                control.extend(mock_u32(MOCK_STREAM_CHANNEL));
                send_mock_packet(&mut stream, u32::MAX, &control)
                    .expect("send control event");

                // 连续发送 30 包 20ms PCM（440 Hz 正弦波）。
                for packet_index in 0..30usize {
                    let samples = sine_wave_phase(
                        tone_freq,
                        amplitude,
                        44_100,
                        phase_index,
                        MOCK_PACKET_SAMPLES,
                    );
                    phase_index += MOCK_PACKET_SAMPLES;
                    let mut pcm = Vec::with_capacity(MOCK_PACKET_SAMPLES * 4);
                    for sample in samples {
                        pcm.extend_from_slice(&sample.to_le_bytes());
                    }
                    if send_mock_packet(&mut stream, MOCK_STREAM_CHANNEL, &pcm).is_err() {
                        return;
                    }
                    if packet_index == 0 {
                        record(events, "pcm");
                    }
                    thread::sleep(Duration::from_millis(2));
                }
            }
            6 => {
                // DELETE_RECORD_STREAM
                let mut reader = MockTagReader::new(args);
                assert_eq!(reader.u32(), MOCK_STREAM_CHANNEL);
                assert!(reader.is_empty());
                record(events, "delete");
                send_mock_reply(&mut stream, tag, &[]).expect("send delete reply");
                return;
            }
            other => {
                record(events, &format!("unknown:{other}"));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pulse 客户端协议测试
// ---------------------------------------------------------------------------

#[test]
fn pulse_client_handshake_pcm_and_delete_against_mock_server() {
    let server = MockPulseServer::start(1000.0, 0.4);
    let mut stream = PulseRecordStream::open(&server.path).expect("open mock pulse stream");
    assert_eq!(stream.channel(), MOCK_STREAM_CHANNEL);
    assert!(server.wait_event("auth", 1, Duration::from_secs(1)));
    assert!(server.wait_event("set_client_name", 1, Duration::from_secs(1)));
    assert!(server.wait_event("create", 1, Duration::from_secs(1)));

    let mut total_samples = 0usize;
    let mut peak = 0.0f32;
    let deadline = Instant::now() + Duration::from_secs(2);
    while total_samples < MOCK_PACKET_SAMPLES * 4 && Instant::now() < deadline {
        match stream.read_pcm(Duration::from_millis(500)).expect("read pcm") {
            Some(samples) => {
                assert_eq!(samples.len(), MOCK_PACKET_SAMPLES);
                total_samples += samples.len();
                for sample in samples {
                    assert!(sample.is_finite());
                    peak = peak.max(sample.abs());
                }
            }
            None => {}
        }
    }
    assert!(total_samples >= MOCK_PACKET_SAMPLES * 4);
    assert!(peak > 0.2, "mock tone peak too low: {peak}");

    stream.close().expect("delete record stream");
    assert!(server.wait_event("delete", 1, Duration::from_secs(1)));
    // close 幂等。
    stream.close().expect("idempotent close");
}

#[test]
fn pulse_client_reports_missing_socket() {
    let dir = TempDir::new("spectrum-nosock-client");
    let missing = dir.path().join("native");
    match PulseRecordStream::open(&missing) {
        Err(PulseError::Io(err)) => {
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }
        other => panic!("expected NotFound io error, got {other:?}"),
    }
}

#[test]
fn pulse_path_resolution_unit() {
    assert_eq!(
        pulse::resolve_socket_path_from(Some("unix:/tmp/x"), None),
        Some(PathBuf::from("/tmp/x"))
    );
    assert_eq!(
        pulse::resolve_socket_path_from(None, Some("/run/user/1000")),
        Some(PathBuf::from("/run/user/1000/pulse/native"))
    );
    assert_eq!(pulse::resolve_socket_path_from(Some("tcp:host"), None), None);
}

// ---------------------------------------------------------------------------
// Hub / 控制器集成测试
// ---------------------------------------------------------------------------

fn new_hub() -> Arc<Hub> {
    Arc::new(Hub::new(
        "spectrum-test".to_owned(),
        vec!["core".to_owned()],
    ))
}

fn subscribe_spectrum(hub: &Hub, capacity: usize) -> (u64, Receiver<Vec<u8>>) {
    let (tx, rx) = sync_channel(capacity);
    let id = hub.add_client(tx);
    let change = hub
        .handle(
            id,
            Message::Hello(Hello {
                proto: PROTOCOL_VERSION,
                client: "spectrum-test".to_owned(),
                pid: u64::from(std::process::id()),
            }),
        )
        .expect("hello");
    assert!(change.activated.is_empty());
    match recv_sink_message(&rx) {
        Message::Welcome(_) => {}
        other => panic!("expected welcome, got {other:?}"),
    }
    let change = hub
        .handle(
            id,
            Message::Sub(Topics {
                topics: vec![TOPIC.to_owned()],
            }),
        )
        .expect("subscribe");
    assert!(change.activated.iter().any(|topic| topic == TOPIC));
    (id, rx)
}

fn decode_bars(state: &Value) -> Vec<f32> {
    match state.get("bars") {
        Some(Value::Bytes(bytes)) => bytes
            .chunks_exact(4)
            .map(|chunk| {
                let bits = u32::from(chunk[0])
                    | (u32::from(chunk[1]) << 8)
                    | (u32::from(chunk[2]) << 16)
                    | (u32::from(chunk[3]) << 24);
                f32::from_bits(bits)
            })
            .collect(),
        other => panic!("bars missing or not bytes: {other:?}"),
    }
}

fn wait_for_snapshot<F>(
    rx: &Receiver<Vec<u8>>,
    timeout: Duration,
    mut predicate: F,
) -> Snapshot
where
    F: FnMut(&Snapshot) -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for matching spectrum snapshot"
        );
        match rx.recv_timeout(remaining) {
            Ok(frame) => match decode_message(&frame).expect("decode frame") {
                Message::Snapshot(snapshot) if snapshot.topic == TOPIC => {
                    if predicate(&snapshot) {
                        return snapshot;
                    }
                }
                Message::Snapshot(_) => {}
                other => panic!("unexpected message while waiting snapshot: {other:?}"),
            },
            Err(err) => panic!("timed out waiting for snapshot: {err:?}"),
        }
    }
}

fn call_rpc(
    hub: &Hub,
    client_id: u64,
    rx: &Receiver<Vec<u8>>,
    call_id: u64,
    method: &str,
    args: Value,
) -> Reply {
    hub.handle(
        client_id,
        Message::Call(Call {
            id: call_id,
            method: method.to_owned(),
            args,
        }),
    )
    .expect("rpc call");
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            !remaining.is_zero(),
            "timed out waiting for reply to {method}"
        );
        let frame = rx.recv_timeout(remaining).expect("reply frame");
        match decode_message(&frame).expect("decode reply frame") {
            Message::Reply(reply) if reply.id == call_id => return reply,
            Message::Reply(_) | Message::Snapshot(_) => continue,
            other => panic!("unexpected message while waiting reply: {other:?}"),
        }
    }
}

fn parked_state_is_zero(hub: &Hub, bar_count: u64, available: Option<bool>) -> bool {
    match hub.cached_state(TOPIC) {
        Some((_, state)) => {
            let bars = decode_bars(&state);
            state.as_bool("active") == Some(false)
                && state.as_bool("available") == available
                && state.as_u64("barCount") == Some(bar_count)
                && bars.len() == bar_count as usize
                && bars.iter().all(|&value| value == 0.0)
        }
        None => false,
    }
}

#[test]
fn strict_double_gate_controls_stream_and_publishes_spectrum() {
    let server = MockPulseServer::start(440.0, 0.4);
    let hub = new_hub();
    let controller = SpectrumController::spawn(
        hub.clone(),
        SpectrumConfig {
            bar_count: 32,
            fps: 60,
            require_playback: true,
            socket_path: Some(server.path.clone()),
        },
    );
    let (client, rx) = subscribe_spectrum(&hub, 2048);

    // 仅订阅、playback_active=false：不建流，保持 parked 零状态。
    thread::sleep(Duration::from_millis(250));
    assert_eq!(
        server.event_count("accept"),
        0,
        "must not connect while playback gate is closed"
    );
    assert_eq!(server.event_count("create"), 0);
    assert!(
        wait_until(
            || parked_state_is_zero(&hub, 32, Some(false)),
            Duration::from_secs(1)
        ),
        "expected parked available=false zero state, got {:?}",
        hub.cached_state(TOPIC)
    );

    // 通过 RPC 打开 playback 门控：建流并推送非零频谱快照。
    let reply = call_rpc(
        &hub,
        client,
        &rx,
        1,
        "spectrum.set_playback_active",
        Value::object([("active", Value::Bool(true))]),
    );
    assert!(reply.ok, "set_playback_active failed: {:?}", reply.error);
    assert!(server.wait_event("create", 1, Duration::from_secs(2)));

    let active_snapshot = wait_for_snapshot(&rx, Duration::from_secs(2), |snapshot| {
        snapshot.state.get("active") == Some(&Value::Bool(true))
            && snapshot
                .state
                .get("bars")
                .map(|_| {
                    let bars = decode_bars(&snapshot.state);
                    bars.len() == 32 && peak_value(&bars) > 0.5
                })
                .unwrap_or(false)
    });
    assert_eq!(active_snapshot.state.as_bool("available"), Some(true));
    assert_eq!(active_snapshot.state.as_u64("barCount"), Some(32));
    let bars = decode_bars(&active_snapshot.state);
    assert_eq!(bars.len(), 32);
    assert!(bars.iter().all(|&value| (0.0..=1.0).contains(&value)));
    // mock 播放 440 Hz 正弦波：对应柱应为峰值。
    let audio_peak_bar = peak_index(&bars);
    let (low, high) = bar_frequency_range(32, audio_peak_bar);
    assert!(
        low <= 440.0 && 440.0 < high,
        "440 Hz peak landed on wrong bar {audio_peak_bar} [{low}, {high})"
    );

    // 关闭 playback 门控：立即释放流并推送全零帧，然后停发。
    controller.set_playback_active(false);
    assert!(
        server.wait_event("delete", 1, Duration::from_secs(2)),
        "stream must be released when playback gate closes"
    );
    let parked_snapshot = wait_for_snapshot(&rx, Duration::from_secs(2), |snapshot| {
        snapshot.state.get("active") == Some(&Value::Bool(false))
    });
    assert_eq!(parked_snapshot.state.as_bool("available"), Some(true));
    assert_eq!(parked_snapshot.state.as_u64("barCount"), Some(32));
    let parked_bars = decode_bars(&parked_snapshot.state);
    assert_eq!(parked_bars.len(), 32);
    assert!(parked_bars.iter().all(|&value| value == 0.0));

    match rx.recv_timeout(Duration::from_millis(180)) {
        Err(RecvTimeoutError::Timeout) => {}
        Ok(frame) => panic!(
            "unexpected frame after parked zero: {:?}",
            decode_message(&frame)
        ),
        Err(RecvTimeoutError::Disconnected) => panic!("client disconnected"),
    }

    // 再次打开门控 → 第二次建流，随后通过退订关闭门控也应释放流并归零。
    controller.set_playback_active(true);
    assert!(server.wait_event("create", 2, Duration::from_secs(2)));
    let active_again = wait_for_snapshot(&rx, Duration::from_secs(2), |snapshot| {
        snapshot.state.get("active") == Some(&Value::Bool(true))
            && peak_value(&decode_bars(&snapshot.state)) > 0.5
    });
    assert_eq!(active_again.state.as_bool("available"), Some(true));

    hub.handle(
        client,
        Message::Unsub(Topics {
            topics: vec![TOPIC.to_owned()],
        }),
    )
    .expect("unsubscribe");
    assert!(
        server.wait_event("delete", 2, Duration::from_secs(2)),
        "stream must be released when last subscriber leaves"
    );
    assert!(
        wait_until(
            || parked_state_is_zero(&hub, 32, Some(true)),
            Duration::from_secs(2)
        ),
        "expected parked zero state after unsubscribe, got {:?}",
        hub.cached_state(TOPIC)
    );

    drop(controller);
    // controller 停止后已释放所有线程与连接。
    assert_eq!(server.event_count("delete"), 2);
    assert_eq!(server.event_count("create"), 2);
}

#[test]
fn silence_500ms_releases_stream_and_enters_silent_sleep() {
    let server = MockPulseServer::start(440.0, 0.0);
    let hub = new_hub();
    let controller = SpectrumController::spawn(
        hub.clone(),
        SpectrumConfig {
            bar_count: 16,
            fps: 60,
            require_playback: true,
            socket_path: Some(server.path.clone()),
        },
    );
    let (_client, rx) = subscribe_spectrum(&hub, 2048);
    controller.set_playback_active(true);
    assert!(server.wait_event("create", 1, Duration::from_secs(2)));

    // 连续 500 ms 零样本后：输出全零 active=false 帧并释放流。
    let zero_snapshot = wait_for_snapshot(&rx, Duration::from_secs(3), |snapshot| {
        snapshot.state.get("active") == Some(&Value::Bool(false))
            && snapshot.state.get("available") == Some(&Value::Bool(true))
    });
    assert_eq!(zero_snapshot.state.as_bool("available"), Some(true));
    assert_eq!(zero_snapshot.state.as_u64("barCount"), Some(16));
    let bars = decode_bars(&zero_snapshot.state);
    assert_eq!(bars.len(), 16);
    assert!(bars.iter().all(|&value| value == 0.0));
    assert!(
        server.wait_event("delete", 1, Duration::from_secs(2)),
        "stream must be released after 500ms silence"
    );

    // 静音休眠期间不持有流、不重连、不推帧。
    thread::sleep(Duration::from_millis(1100));
    assert_eq!(
        server.event_count("create"),
        1,
        "silent sleep must not reconnect on its own"
    );
    match rx.recv_timeout(Duration::from_millis(100)) {
        Err(RecvTimeoutError::Timeout) => {}
        Ok(frame) => panic!(
            "unexpected frame during silent sleep: {:?}",
            decode_message(&frame)
        ),
        Err(RecvTimeoutError::Disconnected) => panic!("client disconnected"),
    }

    // 外部事件（门控重新打开）唤醒后重新建流。
    controller.set_playback_active(false);
    controller.set_playback_active(true);
    assert!(server.wait_event("create", 2, Duration::from_secs(2)));
    drop(controller);
}

#[test]
fn rpc_configure_updates_bar_count_and_validates_inputs() {
    let dir = TempDir::new("spectrum-rpc");
    let missing = dir.path().join("native");
    let hub = new_hub();
    let controller = SpectrumController::spawn(
        hub.clone(),
        SpectrumConfig {
            bar_count: 32,
            fps: 60,
            require_playback: true,
            socket_path: Some(missing),
        },
    );
    let (client, rx) = subscribe_spectrum(&hub, 256);
    assert!(wait_until(
        || parked_state_is_zero(&hub, 32, Some(false)),
        Duration::from_secs(1)
    ));

    let reply = call_rpc(
        &hub,
        client,
        &rx,
        1,
        "spectrum.configure",
        Value::object([
            ("barCount", Value::Unsigned(48)),
            ("fps", Value::Unsigned(30)),
            ("requirePlayback", Value::Bool(false)),
        ]),
    );
    assert!(reply.ok, "configure failed: {:?}", reply.error);
    let result = reply.result.expect("configure result");
    assert_eq!(result.as_u64("barCount"), Some(48));
    assert_eq!(result.as_u64("fps"), Some(30));
    assert_eq!(result.as_bool("requirePlayback"), Some(false));

    assert!(
        wait_until(
            || parked_state_is_zero(&hub, 48, Some(false)),
            Duration::from_secs(2)
        ),
        "cached state must follow barCount change, got {:?}",
        hub.cached_state(TOPIC)
    );

    // 恢复严格双重门控并测试非法参数。
    let reply = call_rpc(
        &hub,
        client,
        &rx,
        2,
        "spectrum.configure",
        Value::object([("requirePlayback", Value::Bool(true))]),
    );
    assert!(reply.ok);
    assert_eq!(
        reply.result.expect("result").as_bool("requirePlayback"),
        Some(true)
    );

    let invalid_cases = [
        (3, Value::object([("barCount", Value::Unsigned(8))])),
        (4, Value::object([("barCount", Value::Unsigned(65))])),
        (5, Value::object([("fps", Value::Unsigned(0))])),
        (6, Value::object([("fps", Value::Unsigned(121))])),
        (7, Value::object([("barCount", Value::Bool(true))])),
        (8, Value::object([("requirePlayback", Value::Unsigned(1))])),
    ];
    for (call_id, args) in invalid_cases {
        let reply = call_rpc(&hub, client, &rx, call_id, "spectrum.configure", args);
        assert!(!reply.ok, "invalid configure call {call_id} unexpectedly ok");
    }

    let reply = call_rpc(
        &hub,
        client,
        &rx,
        9,
        "spectrum.set_playback_active",
        Value::object([("active", Value::Bool(true))]),
    );
    assert!(reply.ok);
    assert_eq!(
        reply.result.expect("result").as_bool("playbackActive"),
        Some(true)
    );
    let reply = call_rpc(
        &hub,
        client,
        &rx,
        10,
        "spectrum.set_playback_active",
        Value::Map(Vec::new()),
    );
    assert!(!reply.ok, "missing active must be rejected");

    let _ = controller;
}

#[test]
fn missing_pulse_socket_degrades_gracefully() {
    let dir = TempDir::new("spectrum-missing");
    let missing = dir.path().join("pulse").join("native");
    let hub = new_hub();
    let controller = SpectrumController::spawn(
        hub.clone(),
        SpectrumConfig {
            bar_count: 16,
            fps: 60,
            require_playback: true,
            socket_path: Some(missing.clone()),
        },
    );
    let (_client, _rx) = subscribe_spectrum(&hub, 64);
    assert!(wait_until(
        || parked_state_is_zero(&hub, 16, Some(false)),
        Duration::from_secs(1)
    ));

    controller.set_playback_active(true);
    thread::sleep(Duration::from_millis(300));
    assert!(
        parked_state_is_zero(&hub, 16, Some(false)),
        "missing socket must stay available=false zero state, got {:?}",
        hub.cached_state(TOPIC)
    );
    assert!(!missing.exists(), "engine must not create a socket");

    // 不应产生任何非零 active 帧。
    while let Ok(frame) = _rx.try_recv() {
        if let Message::Snapshot(snapshot) = decode_message(&frame).expect("decode") {
            assert_eq!(snapshot.state.as_bool("active"), Some(false));
            assert!(decode_bars(&snapshot.state).iter().all(|&v| v == 0.0));
        }
    }
    drop(controller);
}

#[test]
#[ignore = "requires live host pipewire-pulse"]
fn real_pipewire_pulse_handshake_if_available() {
    let Some(path) = pulse::resolve_socket_path() else {
        eprintln!("SKIP: no pulse socket path resolved from environment");
        return;
    };
    if !path.exists() {
        eprintln!("SKIP: {} does not exist", path.display());
        return;
    }
    let mut stream = match PulseRecordStream::open(&path) {
        Ok(stream) => stream,
        Err(PulseError::Server(4)) => {
            // NOENTITY：当前服务器没有默认 sink / monitor 源，跳过（不做任何设备/音量改动）。
            eprintln!("SKIP: {} has no default monitor source", path.display());
            return;
        }
        Err(err) => panic!("handshake with {} failed: {err}", path.display()),
    };
    let channel = stream.channel();
    let mut total_samples = 0usize;
    let mut peak = 0.0f32;
    let deadline = Instant::now() + Duration::from_secs(2);
    while total_samples == 0 && Instant::now() < deadline {
        match stream.read_pcm(Duration::from_millis(200)) {
            Ok(Some(samples)) => {
                assert!(!samples.is_empty());
                for sample in &samples {
                    assert!(sample.is_finite(), "non-finite PCM from pipewire-pulse");
                    peak = peak.max(sample.abs());
                }
                total_samples += samples.len();
            }
            Ok(None) => {}
            Err(err) => panic!("read PCM from {} failed: {err}", path.display()),
        }
    }
    eprintln!(
        "pipewire-pulse handshake ok: path={} channel={channel} samples={total_samples} peak={peak}",
        path.display()
    );
    stream.close().expect("delete record stream");
    assert!(
        total_samples > 0,
        "pipewire-pulse stream delivered no PCM within 2s"
    );
}
