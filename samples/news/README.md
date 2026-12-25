# News

News reader that fetches JSON stories over HTTPS, keeps an offline copy with `saved source`, supports pull-to-refresh and search, and displays offline and timeout errors clearly.

Check, test, and inspect the screen:

```
drip check samples/news/main.drip
drip test samples/news/main.drip
drip show samples/news/main.drip
drip show samples/news/main.drip "keeps offline copy"
```
