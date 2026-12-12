use super::{Client, Error};
use rusterisk_api::calls::{CallId, CallOperation, CallRequest, CallSnapshot};

impl Client {
    fn call_request(
        &self,
        operation: CallOperation,
        id: &CallId,
    ) -> Result<reqwest::RequestBuilder, Error> {
        let mut url = self.base.clone();
        url.set_path(&operation.path().replace("{id}", id.as_str()));
        let method = reqwest::Method::from_bytes(operation.method().upper().as_bytes())
            .map_err(|_| Error::Invalid("invalid call method"))?;
        Ok(self.http.request(method, url))
    }

    pub async fn originate(
        &self,
        id: &CallId,
        request: &CallRequest,
    ) -> Result<CallSnapshot, Error> {
        let response = self
            .call_request(CallOperation::Originate, id)?
            .json(request)
            .send()
            .await?;
        Self::decode_response(response).await
    }

    pub async fn call(&self, id: &CallId) -> Result<CallSnapshot, Error> {
        Self::decode_response(self.call_request(CallOperation::Get, id)?.send().await?).await
    }

    pub async fn end_call(&self, id: &CallId) -> Result<(), Error> {
        Self::decode_response(self.call_request(CallOperation::End, id)?.send().await?).await
    }
}
