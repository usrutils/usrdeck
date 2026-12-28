<!--
SPDX-FileCopyrightText: 2026 Arne K.
SPDX-License-Identifier: CC-BY-NC-4.0
-->

# Weather

The action Weather shows the weather at a place that you choose, on a key or on the touch strip. It gets it from [Open-Meteo](https://open-meteo.com/), without an account and without a key.

| View | |
|---|---|
| Now | Temperature, high and low of today. On wider widgets also the chance of rain, how much of it, the wind, how warm it feels, and the next hours |
| The next hours | Time, sky, temperature and chance of rain for each hour |
| The next days | High and low, sky and chance of rain for each day, up to eight days |

A press, a tap or the dial goes to the next view. After 30 seconds the widget shows again what you chose under **Show**. With **Several in turn** it changes by itself, as the [system monitor](levels.md#system-monitor) does.

The wider the widget, the more hours and days fit. A widget of 600 pixels or more shows the next hours beside the weather of now.

## Choose a place

1. Enter the name of your town or village under **Find a place** in the settings of the widget, such as `Berlin`. For places that share a name, add the country, such as `Berlin, Germany`.
2. Wait a moment, and then choose one of the places under **Place**. The widget shows nothing before that.

If your place is not in the list, enter a larger one nearby, or coordinates: first the latitude, then the longitude, such as `52.52, 13.41`. Maps on the internet show them for every point. With coordinates, nothing is searched for on the internet.

With [`usrdeckctl`](../reference/usrdeckctl.md), search for a name first and then choose one of the places:

```sh
usrdeckctl item add key2 weather/weather search=Berlin
usrdeckctl action show weather/weather
usrdeckctl item set key2 "place=52.52 13.41 Berlin"
```

`action show` searches, waits for the answer and lists the places under `place`. With `--json` it also says in which region and country each one is.

If you know the coordinates, you need no search. `place` is the latitude, the longitude and a name of your choice, with spaces between them and a point in both numbers. As this place is in no list, add `--unchecked`:

```sh
usrdeckctl item add key2 weather/weather "place=52.52 13.41 Berlin" --unchecked
```

To use one place for all widgets, choose it in the settings of the Weather plugin instead. Widgets use that one as long as they have none of their own.

usrdeck never finds out by itself where you are, not from your IP address and not from the system.

## Units and time

Temperature, wind and rain follow the units in the [settings of usrdeck](../reference/settings.md). Without a choice there, that is what is usual in the region of your system. All times are those of the place, not of your computer. Under **Advanced** you can choose between 24 and 12 hours.

## What goes where { #source }

Nothing is sent before you have searched for a place or chosen one. A name that came with a widget is not sent just because the widget is on the deck.

| To | When | What |
|---|---|---|
| `geocoding-api.open-meteo.com` | You enter a name under **Find a place**. Or a widget without a place came with a name, from `usrdeckctl`, an import or a copy, and you open its settings or run `usrdeckctl action show weather/weather` | The name |
| `api.open-meteo.com` | A widget with weather is on the deck, or a page listens. For each place at most every 15 minutes | Its coordinates, rounded to two decimals, which is about a kilometer |

Both also see your IP address, as every server does, and the version of usrdeck. Nothing else about you is sent. Open-Meteo says in its [terms](https://open-meteo.com/en/terms) that its logs can have IP addresses and coordinates in them and are deleted after 90 days.

The places are in the settings of the widget. A profile that you export has them in it, so check that before you pass one on. If the place is only in the settings of the plugin, it is not in the profile.

The last answers for up to 20 places are in `weather.json` in the [state folder](../reference/settings.md). Only your user can read the file. usrdeck uses it when there is no network, and shows how old the values are when they are older than 90 minutes. Places are not in logs or crash reports.

**Source and license:** Weather data by [Open-Meteo.com](https://open-meteo.com/), under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). usrdeck rounds the values and converts the units. The names of places are from [GeoNames](https://www.geonames.org/), also under CC BY 4.0. usrdeck has no connection to either of them.

!!! note "Only for private use"

    The free service of Open-Meteo is for non-commercial use. If you use your deck at work or to earn money, read its [terms](https://open-meteo.com/en/terms). You may need a paid plan or a server of your own.

## Another server { #server }

In the settings of the plugin, under **Advanced**, you can enter the address of another server that works like Open-Meteo:

- With a paid plan: `https://customer-api.open-meteo.com/?apikey=…`
- Your own: see [how to run Open-Meteo yourself](https://github.com/open-meteo/open-meteo)

The address has to start with `https://`. `http://` is only possible for your computer and your own network. A key in the address is not kept secret from other programs that you run. The search has an address of its own.

## In your own widgets

A page in the widget Custom, an [HTML widget](../customize/html-widgets.md) or a plugin can use the weather with the permission `plugin:weather`. It gets the weather at the place in the settings of the plugin.

```js
const { weather } = usrdeck.plugins;
const show = (now) => (text.textContent = `${Math.round(now.temperature)}°`);
show(await weather.now());
weather.on("change", show);
```

| | |
|---|---|
| `now()` | `temperature`, `feels_like`, `high`, `low`, `rain_chance`, `rain`, `wind`, `code`, `is_day`, and `updated` |
| `hours()` | A list of the next hours with `time`, `temperature`, `rain_chance`, `rain`, `code` and `is_day` |
| `days()` | A list that starts today, with `in_days`, `high`, `low`, `rain_chance`, `rain` and `code` |
| `on("change", run)` | Gets the same as `now()` when there is new weather |

Temperatures are in °C, `rain` is in mm, `wind` in km/h and `rain_chance` in percent. `time` and `updated` are seconds since 1970. `code` is a [WMO weather code](https://open-meteo.com/en/docs#weather_variable_documentation). `null` stands for something that is not known.

If your page shows this data, name Open-Meteo on it or where you publish it, as the license asks.

!!! warning "Weather can give a region away"

    A page never gets the name or the coordinates of the place. But somebody who knows the weather and when it gets dark can guess the region. Think of that before you also allow a page `network:…`.

## When it does not work

| usrdeck says | |
|---|---|
| Choose a place | Neither the widget nor the plugin has one |
| The weather server cannot be reached | Check your network. usrdeck tries again after one minute, and then less and less often |
| The weather server has had too many requests | usrdeck asks again after an hour |
| The weather server does not answer as expected | Check the address under **Advanced** |
