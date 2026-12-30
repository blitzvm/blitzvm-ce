<!DOCTYPE html>
<html lang="{{ str_replace('_', '-', app()->getLocale()) }}">
<head><meta charset="utf-8"><title>Form</title></head>
<body>
@if (session('status'))
<p class="status">{{ session('status') }}</p>
@endif
@if ($errors->any())
<ul>
@foreach ($errors->all() as $error)
  <li>{{ $error }}</li>
@endforeach
</ul>
@endif
<form method="POST" action="{{ url('/form') }}">
  @csrf
  <input name="name" value="{{ old('name') }}" @class(['bad' => $errors->has('name')])>
  @error('name')<span>{{ $message }}</span>@enderror
  <input name="email" value="{{ old('email') }}">
  <input name="age" value="{{ old('age') }}">
  <input name="when" value="{{ old('when') }}">
  <button>Send</button>
</form>
</body>
</html>
