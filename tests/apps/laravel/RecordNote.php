<?php

namespace App\Jobs;

use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Queue\Queueable;
use Illuminate\Support\Facades\DB;
use Illuminate\Support\Facades\Log;

class RecordNote implements ShouldQueue
{
    use Queueable;

    public function __construct(public string $body) {}

    public function handle(): void
    {
        Log::info('recording', ['body' => $this->body]);
        DB::table('notes')->insert(['body' => $this->body]);
    }
}
