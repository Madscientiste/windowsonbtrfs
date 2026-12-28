using System;
using System.Collections.Generic;
using System.IO;
using System.Threading;

// One thread uses more memory than the computer has, so Windows keeps moving memory to the page file and back.
// The others save new files, which makes the driver write its whole index.
public static class LowMemory
{
    static volatile bool stop;
    static long saves, pages, megabytes;

    static void Eat(object megabytesWanted)
    {
        var blocks = new List<byte[]>();
        var random = new Random(1);
        var noise = new byte[1 << 20];
        random.NextBytes(noise);
        try
        {
            while (!stop && megabytes < (long)megabytesWanted)
            {
                // Random bytes don't compress, and a number in each page keeps the pages different.
                var block = new byte[16 << 20];
                for (int i = 0; i < 16; i++) Buffer.BlockCopy(noise, 0, block, i << 20, 1 << 20);
                for (int i = 0; i < block.Length; i += 4096) BitConverter.GetBytes(megabytes * 4096 + i).CopyTo(block, i);
                blocks.Add(block);
                megabytes += 16;
            }
        }
        catch (OutOfMemoryException) { }
        while (!stop)
        {
            blocks[random.Next(blocks.Count)][random.Next(16 << 20)]++;
            Interlocked.Increment(ref pages);
        }
    }

    static void Save(object folder)
    {
        var data = new byte[200000];
        for (int i = 0; !stop; i++)
        {
            string path = folder + "-" + i % 50;
            using (var f = new FileStream(path + ".new", FileMode.Create)) { f.Write(data, 0, data.Length); f.Flush(true); }
            File.Delete(path);
            File.Move(path + ".new", path);
            Interlocked.Increment(ref saves);
        }
    }

    public static void Run(string folder, long megabytesWanted, int seconds, Action<string> say)
    {
        var threads = new List<Thread> { new Thread(Eat) };
        threads[0].Start(megabytesWanted);
        for (int i = 0; i < 4; i++)
        {
            threads.Add(new Thread(Save));
            threads[i + 1].Start(Path.Combine(folder, "file" + i));
        }
        long before = 0;
        for (int i = 0; i < seconds; i++)
        {
            Thread.Sleep(1000);
            long now = Interlocked.Read(ref saves);
            say("BEAT " + i + ": " + megabytes + " MB used, " + pages + " pages touched, " + (now - before) + " saves");
            before = now;
        }
        stop = true;
        threads.ForEach(t => t.Join());
    }
}
