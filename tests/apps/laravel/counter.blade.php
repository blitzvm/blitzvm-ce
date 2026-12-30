<!DOCTYPE html>
<html lang="{{ str_replace('_', '-', app()->getLocale()) }}">
<head><meta charset="utf-8"><title>Counter</title></head>
<body>
<p>Visits: {{ $n }}</p>
@if($n > 1)<p>again</p>@endif
</body>
</html>
