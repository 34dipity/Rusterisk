use super::{Client, Error};
use rusterisk_api::calls::{CallEvent, CallId, CallOperation, CallRequest, CallSnapshot};
use std::time::Duration;

pub struct CallEvents {
    response: reqwest::Response,
    buffer: Vec<u8>,
}

impl CallEvents {
    pub async fn next(&mut self) -> Result<Option<CallEvent>, Error> {
        loop {
            if let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
                let event = serde_json::from_slice(&self.buffer[..end])?;
                self.buffer.drain(..=end);
                return Ok(Some(event));
            }
            let Some(chunk) = self.response.chunk().await? else {
                return if self.buffer.is_empty() {
                    Ok(None)
                } else {
                    Err(Error::Invalid("incomplete event line"))
                };
            };
            if chunk.len() > super::MAX_RESPONSE - self.buffer.len() {
                return Err(Error::Capacity);
            }
            self.buffer.extend_from_slice(&chunk);
        }
    }
}

impl Client {
    pub async fn call_api_version(&self) -> Result<String, Error> {
        #[derive(serde::Deserialize)]
        struct Document {
            info: Info,
        }
        #[derive(serde::Deserialize)]
        struct Info {
            version: String,
        }

        let mut url = self.base.clone();
        url.set_path("/openapi.json");
        let response = self
            .http
            .get(url)
            .timeout(Duration::from_secs(10))
            .send()
            .await?;
        Ok(Self::decode_response::<Document>(response)
            .await?
            .info
            .version)
    }

    pub async fn events(&self) -> Result<CallEvents, Error> {
        tokio::time::timeout(Duration::from_secs(10), self.open_events())
            .await
            .map_err(|_| Error::Timeout)?
    }

    async fn open_events(&self) -> Result<CallEvents, Error> {
        let mut url = self.base.clone();
        url.set_path(CallOperation::Events.path());
        let response = self.http.get(url).send().await?;
        if !response.status().is_success() {
            Self::decode_response::<()>(response).await?;
            return Err(Error::Invalid("expected an event stream"));
        }
        Ok(CallEvents {
            response,
            buffer: Vec::new(),
        })
    }

    fn call_request(
        &self,
        operation: CallOperation,
        id: &CallId,
    ) -> Result<reqwest::RequestBuilder, Error> {
        let mut url = self.base.clone();
        url.set_path(&operation.path().replace("{id}", id.as_str()));
        let method = reqwest::Method::from_bytes(operation.method().upper().as_bytes())
            .map_err(|_| Error::Invalid("invalid call method"))?;
        Ok(self
            .http
            .request(method, url)
            .timeout(Duration::from_secs(10)))
    }

    pub async fn originate(
        &self,
        id: &CallId,
        request: &CallRequest,
    ) -> Result<CallSnapshot, Error> {
        if request.from.len() > 32
            || request
                .number
                .strip_prefix('+')
                .unwrap_or(&request.number)
                .len()
                > 32
        {
            return Err(Error::Capacity);
        }
        let response = self
            .call_request(CallOperation::Originate, id)?
            .json(request)
            .send()
            .await?;
        Self::decode_response(response).await
    }

    pub async fn choose_destination(
        &self,
        id: &CallId,
        choice: &rusterisk_api::calls::ChooseDestination,
    ) -> Result<CallSnapshot, Error> {
        let response = self
            .call_request(CallOperation::Choose, id)?
            .json(choice)
            .send()
            .await?;
        Self::decode_response(response).await
    }

    pub async fn call(&self, id: &CallId) -> Result<CallSnapshot, Error> {
        Self::decode_response(self.call_request(CallOperation::Get, id)?.send().await?).await
    }

    pub async fn call_media(
        &self,
        id: &CallId,
        request: &rusterisk_api::calls::MediaRequest,
    ) -> Result<(), Error> {
        if let rusterisk_api::calls::MediaRequest::SendDigits { digits, .. } = request {
            if !(1..=32).contains(&digits.len())
                || digits
                    .chars()
                    .any(|symbol| rusterisk_core::DtmfDigit::from_symbol(symbol).is_none())
            {
                return Err(Error::Invalid("invalid digits"));
            }
        }
        let response = self
            .call_request(CallOperation::Media, id)?
            .json(request)
            .send()
            .await?;
        Self::decode_response(response).await
    }

    pub async fn end_call(&self, id: &CallId) -> Result<(), Error> {
        Self::decode_response(self.call_request(CallOperation::End, id)?.send().await?).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_truncated_line_is_never_a_clean_end_of_stream() -> Result<(), Error> {
        let mut events = CallEvents {
            response: axum::http::Response::new(
                "{\"event\":\"snapshot\",\"calls\":[]}\r\n{\"event\":",
            )
            .into(),
            buffer: Vec::new(),
        };
        assert_eq!(
            events.next().await?,
            Some(CallEvent::Snapshot { calls: Vec::new() })
        );
        assert!(matches!(events.next().await, Err(Error::Invalid(_))));
        Ok(())
    }
}
