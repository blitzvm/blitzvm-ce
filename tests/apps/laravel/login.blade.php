<!DOCTYPE html>
<html lang="{{ str_replace('_', '-', app()->getLocale()) }}">
<head><meta charset="utf-8"><title>Login</title></head>
<body>
@foreach ($errors->all() as $error)<p>{{ $error }}</p>@endforeach
<form method="POST" action="{{ url('/login') }}">@csrf
<input name="email" value="{{ old('email') }}"><input type="password" name="password"><input type="checkbox" name="remember">
<button>Log in</button></form>
</body>
</html>
