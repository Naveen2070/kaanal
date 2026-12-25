---
title: "Streaming events"
sidebar:
  order: 6
---

A `GET` route can answer as **server-sent events**: the connection stays open and the events you wrote arrive one after another. A live ticker, a progress bar, a chat feed or an AI answer that types itself out can be built against it without a backend.

```yaml
endpoints:
  "GET /prices":
    stream:
      interval: 500ms
      events:
        - { event: price, id: "1", data: { symbol: ACME, price: 41.2 } }
        - { event: price, id: "2", data: { symbol: ACME, price: 41.5 } }
        - { event: done, data: "closed" }
```

```console
$ curl -N localhost:8080/prices
event: price
id: 1
data: {"symbol":"ACME","price":41.2}

event: price
id: 2
data: {"symbol":"ACME","price":41.5}

event: done
data: closed
```

The browser side is the ordinary `EventSource`:

```js
const feed = new EventSource("http://localhost:8080/prices");
feed.addEventListener("price", (e) => console.log(JSON.parse(e.data)));
```

The route does not have to be in an OpenAPI spec. Like an `override`, a `stream` defines a route on its own, and the system then needs a gateway to answer it.

## In Studio

Select the component that owns the route, open **Steps** on its **Settings** tab and pick the route. Under **Server-sent events**, **Stream events** starts a stream with one sample event, and the boxes below set the gap, the number of times the list is sent and each event. Data that begins with `{` or `[` and is valid JSON is written as an object or a list; anything else is written as text. **Save** writes `kaanal.yaml`. The section shows on `GET` routes only, and not on one that sets `override`, `collection` or `total`.

## The fields

- **`events`** (required, 1 to 1000): sent in order. Each has `data` (required), and optionally `event` (the name a client listens for) and `id` (what a client sends back as `Last-Event-ID`). A string `data` goes out as written, and a string with several lines becomes several `data:` lines. Anything else (an object, a number, a list) goes out as one line of JSON. `event` and `id` are a single line each.
- **`interval`** (default `1s`, up to `1h`): the gap between two events. The first event goes out at once, so a client sees the stream open straight away. `0s` sends them back to back.
- **`repeat`** (default `1`): how many times the list is sent. `events` times `repeat` is at most 10000. The stream ends after the last event, and an `EventSource` then reconnects, as it does with any server that closes.

A route that streams cannot also set `override`, `collection` or `total`, and only a `GET` can stream. Each of these is refused when the config loads, with the line it is on.

## It is still a route in your system

The request walks its chain first, so everything that shapes a normal route shapes this one:

- **Latency.** The head arrives after the simulated chain time, then the events follow on their own `interval`.
- **Failures.** If the chain fails (chaos, a downed component, a limit, a pinned `error`), the route answers with that failure as JSON, before any event. A stream is not cut halfway by chaos: a `reset` or `malformed` failure gives the same broken one-body response as on any route, not a broken stream.
- **The log.** One entry per request, written when the stream opens, with the trace header on the response. It does not wait for the last event.

A client that disconnects stops the stream at once. A `HEAD` request gets the headers (`Content-Type: text/event-stream`) and no events. The response carries `Cache-Control: no-cache` and `X-Accel-Buffering: no`, so a proxy in front does not hold events back.
