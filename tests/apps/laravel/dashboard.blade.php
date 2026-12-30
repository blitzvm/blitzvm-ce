<!DOCTYPE html>
<html lang="{{ str_replace('_', '-', app()->getLocale()) }}">
<head><meta charset="utf-8"><title>Dashboard</title></head>
<body>
<p>Hello {{ Auth::user()->name }} ({{ Auth::user()->email }}), since {{ Auth::user()->created_at->format('Y') }}</p>
<form method="POST" action="/logout">@csrf<button>Out</button></form>
</body>
</html>
