//! The language routes (change `m6-language-packs`, design D3, D7), each request in a heap future of
//! its own, as the update's. Probe of task 3.1: what passes the guard and names a language is
//! answered 503 `busy`.

use picoserve::ResponseSent;
use picoserve::io::Read;
use picoserve::request::{RequestBodyConnection, RequestParts};
use picoserve::response::ResponseWriter;

use api::error::ApiError;
use api::guard::check_host_origin;
use api::languages;
use api::render::ERROR_BUF;
use api::route::Request;

use super::{Api, NULL_ORIGIN, Wanted, read_body, upload};

/// The request, answered.
pub(super) async fn serve<R: Read, W: ResponseWriter<Error = R::Error>>(
    api: Api,
    parts: RequestParts<'_>,
    mut body: RequestBodyConnection<'_, R>,
    response_writer: W,
) -> Result<ResponseSent, W::Error> {
    let mut buf = [0u8; ERROR_BUF];
    let wanted = Wanted::of(parts.headers());
    // Not read to its end, it is refused as malformed: the guard of the Host still comes first.
    let read = if wanted.framing_is_bad() {
        None
    } else {
        read_body(&mut body).await.ok()
    };
    let host = wanted.host.get(None);
    let origin = wanted.origin.get(Some(NULL_ORIGIN));
    let refusal = api.with_policy(|policy| match read {
        Some(read) => {
            let request = Request {
                method: parts.method().as_bytes(),
                path: parts.path().encoded().as_bytes(),
                host,
                origin,
                content_type: None,
                authorization: None,
                query: &[],
                websocket_upgrade: false,
                body: read,
            };
            languages::parse(policy, &request).err()
        }
        None => check_host_origin(policy, host, origin)
            .err()
            .or(Some(ApiError::InvalidBody)),
    });
    let refusal = refusal.unwrap_or(ApiError::Busy);
    upload::answer(api, body, response_writer, Err(refusal), &mut buf).await
}
