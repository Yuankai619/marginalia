//! Server-sent events, reduced to what the backend sends: the joined `data:` lines of each frame.

/// Splits a byte stream into frames; chunks may end anywhere, also inside a character.
#[derive(Default)]
pub struct FrameParser {
    buffer: Vec<u8>,
}

impl FrameParser {
    /// Adds a chunk and returns the data of every frame it completed. Comments (keep-alives) have none.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.buffer.extend(chunk.iter().filter(|byte| **byte != b'\r'));
        let mut frames = Vec::new();
        while let Some(end) = self.buffer.windows(2).position(|pair| pair == b"\n\n") {
            let frame: Vec<u8> = self.buffer.drain(..end + 2).collect();
            frames.extend(data(&frame));
        }
        frames
    }

    /// The data of a last frame the stream did not terminate.
    pub fn finish(&mut self) -> Option<String> {
        data(&std::mem::take(&mut self.buffer))
    }
}

fn data(frame: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(frame);
    let lines: Vec<&str> = text.lines().filter_map(|line| line.strip_prefix("data:")).map(str::trim_start).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_any_chunking() {
        let stream = "event: job\r\ndata: {\"a\":\"課程\"}\r\n\r\n: keepalive\n\ndata: x\ndata: y\n\ndata: tail";
        for size in 1..stream.len() {
            let mut parser = FrameParser::default();
            let mut frames: Vec<String> = stream.as_bytes().chunks(size).flat_map(|c| parser.push(c)).collect();
            frames.extend(parser.finish());
            assert_eq!(frames, ["{\"a\":\"課程\"}", "x\ny", "tail"], "chunks of {size}");
        }
    }
}
