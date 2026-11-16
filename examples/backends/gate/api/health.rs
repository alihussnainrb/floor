use floor::prelude::*;

#[get(public)]
pub async fn get(_cx: Cx) -> Result<&'static str> {
    Ok("ok")
}
