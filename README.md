A service that allows me to send voice messages through Telegram and automatically organize my workout data, such as weights, sets, and reps. It helps me track my overall progress and easily apply progressive overload.
I was tired of checking WhatsApp voice messages every day, interrupting my music, and writing down how I felt during my workouts in a notebook.

I also wanted to feel just 1% of what Tony Stark feels every day.

For anyone interested in what happens under the hood:
1. We receive messages through a Telegram bot using polling.
2. We check if the messages contain text or audio.
3. If it's audio, we use a local model to convert it into text (faster-whisper in my case).
4. An AI turns the text into typed commands. The implementation of the brain is Codex local agent because I don't want to end up living under a bridge after paying the API bills.
5. Finally, the commands are executed.

<img width="1960" height="1180" alt="{A37050C6-4565-4338-8C6B-33F29F43DE16}" src="https://github.com/user-attachments/assets/ac73374d-6cee-4712-adc3-6e849ad6a168" />
