//! Errors of the streaming API functions, sent to their streams.

use crate::frb_generated::{SseEncode, StreamSink};

/// Run a streaming function's body and send its error, if any, to the
/// stream. The generated Dart code starts a streaming function without
/// awaiting the function's own result, so an error the function returned
/// would never reach the listener: the stream would just end.
pub(crate) fn errors_to_stream<T: SseEncode>(
    events: &StreamSink<T>,
    body: impl FnOnce() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    if let Err(e) = body() {
        // The Dart side may have stopped listening; nothing more to do.
        let _ = events.add_error(e);
    }
    Ok(())
}
