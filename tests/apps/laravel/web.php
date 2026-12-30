<?php

use App\Jobs\RecordNote;
use App\Models\User;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Auth;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Route;

Route::get('/', function () {
    return view('welcome');
});

Route::get('/counter', function (Request $request) {
    $n = $request->session()->increment('n');
    return view('counter', ['n' => $n]);
});

Route::get('/form', fn () => view('form'));

Route::post('/form', function (Request $request) {
    $data = $request->validate([
        'name' => 'required|string|min:3|max:20',
        'email' => 'required|email',
        'age' => 'nullable|integer|between:1,120',
        'when' => 'nullable|date',
    ]);
    return redirect('/form')->with('status', 'Saved '.json_encode($data));
});

Route::get('/login', fn () => view('login'))->name('login');

Route::post('/login', function (Request $request) {
    $credentials = $request->validate(['email' => ['required', 'email'], 'password' => ['required']]);
    if (Auth::attempt($credentials, $request->boolean('remember'))) {
        $request->session()->regenerate();
        return redirect()->intended('/dashboard');
    }
    return back()->withErrors(['email' => __('auth.failed')])->onlyInput('email');
});

Route::get('/dashboard', fn () => view('dashboard'))->middleware('auth');

Route::post('/logout', function (Request $request) {
    Auth::logout();
    $request->session()->invalidate();
    $request->session()->regenerateToken();
    return redirect('/');
});

Route::get('/queue', function () {
    RecordNote::dispatch('hello '.implode(',', array_map('ucfirst', ['a', 'b'])));
    return 'queued '.DB::table('jobs')->count();
});

Route::get('/notes', fn () => response()->json(DB::table('notes')->pluck('body')));

Route::get('/api/users', fn () => User::query()->orderBy('id')->get());

Route::get('/boom', function () {
    throw new RuntimeException('Something broke: '.str_repeat('x', 3));
});

Route::get('/warn', function () {
    $a = [];
    return $a['missing'];
});
