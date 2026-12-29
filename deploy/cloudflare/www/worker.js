export default {
  fetch(request) {
    const url = new URL(request.url)
    return Response.redirect(`https://usefloor.dev${url.pathname}${url.search}`, 308)
  },
}
