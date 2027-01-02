wrk.method = "POST"
wrk.headers["content-type"] = "application/json"
wrk.body = '{"customer":"Ada Lovelace","lines":[{"sku":"A-100","count":2,"price":120},{"sku":"B-200","count":1,"price":75},{"sku":"C-300","count":5,"price":9}]}'
