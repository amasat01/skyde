//! The lines of a long-running command's output as a stream that ends the command when it is
//! dropped.

use futures::stream::BoxStream;
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

/// The state of the stream: the reader and the guard whose `Drop` ends the command.
struct Lines<R, G> {
    reader: BufReader<R>,
    _guard: G,
}

/// The lines of `reader` (newline stripped, invalid UTF-8 replaced). Dropping the stream drops
/// `guard`, which ends the command the output comes from.
pub(crate) fn line_stream<R, G>(reader: R, guard: G) -> BoxStream<'static, String>
where
    R: AsyncRead + Send + Unpin + 'static,
    G: Send + 'static,
{
    let state = Lines {
        reader: BufReader::new(reader),
        _guard: guard,
    };
    Box::pin(futures::stream::unfold(state, next_line))
}

/// The next line, or `None` at the end of the output.
async fn next_line<R: AsyncRead + Unpin, G>(
    mut state: Lines<R, G>,
) -> Option<(String, Lines<R, G>)> {
    let mut bytes = Vec::new();
    match state.reader.read_until(b'\n', &mut bytes).await {
        Ok(0) | Err(_) => None,
        Ok(_) => {
            if bytes.last() == Some(&b'\n') {
                bytes.pop();
            }
            Some((String::from_utf8_lossy(&bytes).into_owned(), state))
        }
    }
}
